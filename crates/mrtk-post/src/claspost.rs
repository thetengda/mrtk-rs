//! post-processing CLAS correction scheduling.
//!
//! fidelity: update_clas in mrtk_postpos.c. This module owns only the L6 byte
//! scheduling, decode-channel state and global SSR application layer; the
//! PPP-RTK positioning driver consumes the prepared channel state separately.

use crate::postpos::ClasInputPlan;
use mrtk_clas::dispatch::{
    check_grid_status, check_grid_status_time, decode_available_with_anchor, feed_byte_with_anchor,
    set_week_ref, week_ref_anchor, week_ref_isset, ChannelState,
};
use mrtk_core::time::Gtime;
use mrtk_nav::has::Ssr;
use std::fs::File;
use std::io::Read;

const CLAS_CH_NUM: usize = 2;
const CSSR_TYPE_MASK: i32 = 1;

fn unix_time(time: Gtime) -> f64 {
    time.sec as f64 + time.frac
}

fn unix_to_gtime(t: f64) -> Gtime {
    let sec = t.floor() as i64;
    Gtime {
        sec,
        frac: t - sec as f64,
    }
}

/// fidelity: clas_update_global — apply an assembled correction's orbit,
/// clock and code/phase-bias rows to the per-channel SSR store consumed by
/// positioning. Representation conversion follows the existing rtksvr lane:
/// correction times are unix seconds here and become Gtime in nav SSR rows.
pub fn apply_clas_global(nav_ssr_ch: &mut [Ssr], corr: &mrtk_clas::corr::ClasCorr, ch: usize) {
    const NAV_MAXCODE: usize = mrtk_nav::has::MAXCODE;
    const CORR_MAXCODE: usize = mrtk_clas::ssr::MAXCODE;
    const MAXSAT: usize = mrtk_clas::ssr::MAXSAT;
    for sat in 1..=MAXSAT {
        let ci = sat - 1;
        let si = ch * MAXSAT + ci;
        let Some(ssr) = nav_ssr_ch.get_mut(si) else {
            continue;
        };
        if corr.prn[ci][4] != 0 {
            for i in 0..NAV_MAXCODE {
                ssr.discnt[i] = 0;
                ssr.pbias[i] = 0.0;
                ssr.cbias[i] = 0.0;
            }
            for (i, &mode) in corr.smode[ci].iter().enumerate().take(CORR_MAXCODE) {
                if (1..=NAV_MAXCODE as i32).contains(&mode) {
                    let j = (mode - 1) as usize;
                    ssr.cbias[j] = corr.cbias[ci][i] as f32;
                    ssr.pbias[j] = corr.pbias[ci][i];
                    ssr.discnt[j] = corr.discnt[ci][i] as i32;
                }
            }
            ssr.udi[4] = corr.udi[ci][4];
            ssr.udi[5] = corr.udi[ci][5];
            ssr.iod[4] = corr.iod[ci][4];
            ssr.iod[5] = corr.iod[ci][5];
            ssr.t0[4] = unix_to_gtime(corr.time[ci][4]);
            ssr.t0[5] = unix_to_gtime(corr.time[ci][5]);
        } else {
            ssr.t0[4] = Gtime::default();
            ssr.t0[5] = Gtime::default();
        }
        if corr.prn[ci][0] != 0 {
            ssr.t0[0] = unix_to_gtime(corr.time[ci][0]);
            ssr.udi[0] = corr.udi[ci][0];
            ssr.iod[0] = corr.iod[ci][0];
            ssr.iode = corr.iode[ci];
            ssr.deph = [corr.deph0[ci], corr.deph1[ci], corr.deph2[ci]];
            ssr.ddeph = [0.0; 3];
        } else {
            ssr.t0[0] = Gtime::default();
        }
        if corr.prn[ci][1] != 0 {
            ssr.t0[1] = unix_to_gtime(corr.time[ci][1]);
            ssr.udi[1] = corr.udi[ci][1];
            ssr.iod[1] = corr.iod[ci][1];
            ssr.dclk = [corr.c0[ci], 0.0, 0.0];
            ssr.update = 1;
        } else {
            ssr.t0[1] = Gtime::default();
        }
    }
}

/// scheduler/file state equivalent to upstream postpos's static fp_clas,
/// clas_path, clas_file, clas_seq and clas_ctx bundle.
pub struct PostClasRuntime {
    pub channels: Vec<ChannelState>,
    pub nav_ssr_ch: Vec<Ssr>,
    pub plan: ClasInputPlan,
    fps: [Option<File>; 2],
    paths: [String; 2],
}

impl PostClasRuntime {
    pub fn new(plan: ClasInputPlan, grid_pos: mrtk_clas::griddef::GridPos) -> Self {
        let channels = (0..CLAS_CH_NUM)
            .map(|_| ChannelState {
                grid_pos: grid_pos.clone(),
                ..Default::default()
            })
            .collect();
        Self {
            channels,
            nav_ssr_ch: vec![Ssr::default(); 2 * mrtk_clas::ssr::MAXSAT],
            plan,
            fps: [None, None],
            paths: [String::new(), String::new()],
        }
    }

    fn input_file_once(
        ch: &mut ChannelState,
        fp: &mut File,
        anchor: Option<mrtk_clas::decode::WeekRefAnchor>,
    ) -> i32 {
        for _ in 0..4096 {
            // fidelity: upstream decoders return 10 only for a completed
            // sync=0 correction message. Other complete messages keep the
            // input loop consuming the subframe instead of reporting their
            // subtype number to the scheduler.
            let before = ch.nret10;
            decode_available_with_anchor(ch, 0, anchor);
            if ch.nret10 > before {
                return 10;
            }
            let mut b = [0u8; 1];
            match fp.read(&mut b) {
                Ok(1) => {
                    let before = ch.nret10;
                    feed_byte_with_anchor(ch, b[0], 0, anchor);
                    if ch.nret10 > before {
                        return 10;
                    }
                }
                _ => return -2,
            }
        }
        0
    }

    fn input_seq_once(
        ch: &mut ChannelState,
        seq: &mut mrtk_clas::l6seq::L6Seq,
        anchor: Option<mrtk_clas::decode::WeekRefAnchor>,
    ) -> i32 {
        for _ in 0..4096 {
            let before = ch.nret10;
            decode_available_with_anchor(ch, 0, anchor);
            if ch.nret10 > before {
                return 10;
            }
            let Some(data) = seq.getc() else {
                return -2;
            };
            let before = ch.nret10;
            feed_byte_with_anchor(ch, data, 0, anchor);
            if ch.nret10 > before {
                return 10;
            }
        }
        0
    }

    fn has_orbit_bank(ch: &ChannelState) -> bool {
        ch.bank.orbits.iter().any(|orbit| orbit.in_use)
    }

    fn backup_valid_multi(&self, obs_time: f64, nch: usize) -> bool {
        self.channels
            .iter()
            .take(nch)
            .any(|ch| mrtk_clas::dispatch::backup_valid(ch, obs_time))
    }

    fn restore_backup_multi(&mut self, obs_time: f64, nch: usize) {
        let mut shared_grid = self.channels.first().map(|ch| ch.grid).unwrap_or_default();
        for ch in self.channels.iter_mut().take(nch) {
            if !mrtk_clas::dispatch::backup_valid(ch, obs_time) {
                mrtk_clas::dispatch::clear_current(ch);
                continue;
            }
            ch.current = ch.backup.clone();
            shared_grid = ch.backup_grid;
            let network = shared_grid.network;
            let clock = mrtk_clas::bank::get_close_clock(
                &ch.bank,
                obs_time,
                ch.current.orbit_time,
                network,
                30.0,
            )
            .map(|ci| ch.bank.clocks[ci].clone());
            if let Some(clock) = clock {
                if ch.current.clock_time != clock.time_gps_s {
                    ch.current.clock_time = clock.time_gps_s;
                    ch.current.l6prn = clock.l6prn;
                    for i in 0..mrtk_clas::ssr::MAXSAT {
                        if clock.prn[i] != 0 {
                            ch.current.time[i][1] = clock.time_gps_s;
                            ch.current.prn[i][1] = clock.prn[i];
                            ch.current.udi[i][1] = clock.udi[i];
                            ch.current.iod[i][1] = clock.iod[i];
                            ch.current.c0[i] = clock.c0[i];
                            ch.current.flag[i] |= 0x02;
                        } else {
                            ch.current.flag[i] &= !0x02;
                            ch.current.prn[i][1] = 0;
                        }
                    }
                }
            }
        }
        if let Some(first) = self.channels.first_mut() {
            first.grid = shared_grid;
        }
    }

    fn backup_current_multi(&mut self, grid: mrtk_clas::gridsel::ClasGrid, nch: usize) {
        for ch in self.channels.iter_mut().take(nch) {
            ch.backup = ch.current.clone();
            ch.backup_grid = grid;
        }
    }

    fn select_shared_grid(&mut self, pos_llh: [f64; 2], gridsel: i32) -> usize {
        let Some(first) = self.channels.first() else {
            return 0;
        };
        let mut grid = first.grid;
        let n = mrtk_clas::gridsel::select_grid(&self.channels, &mut grid, pos_llh, gridsel);
        if let Some(first) = self.channels.first_mut() {
            first.grid = grid;
        }
        n
    }

    /// fidelity: the correction-fetch prologue of ppp_rtk_pos for post input.
    /// Grid selection is shared across channels; retrieval uses the post
    /// bank lookup at the observation epoch, then at the frozen
    /// L6 buffer epoch. The Rust `bank_get_close_realtime` temporal chain is
    /// the upstream unshifted one; the misnamed non-realtime wrapper retains a
    /// legacy experimental vintage shift and must not be consumed here; OR channel semantics back up good snapshots, clear
    /// failed channels and bridge short gaps. Post L6 files do not run the
    /// realtime interleaved-source router, so upstream's merge-silent test is
    /// always false (l6lock_time remains unset), exactly as in postpos.
    pub fn prepare_corrections(
        &mut self,
        pos_llh: [f64; 2],
        obs_time: f64,
        nch: usize,
        gridsel: i32,
    ) -> bool {
        if nch == 0 || self.channels.is_empty() {
            return false;
        }
        let nch = nch.min(CLAS_CH_NUM).min(self.channels.len());
        let nn = self.select_shared_grid(pos_llh, gridsel);
        let mut use_backup = false;
        if nn == 0 {
            if !self.backup_valid_multi(obs_time, nch) {
                return false;
            }
            self.restore_backup_multi(obs_time, nch);
            use_backup = true;
        }

        if !use_backup {
            let network = self.channels.first().map(|ch| ch.grid.network).unwrap_or(0);
            let mut chok = [false; 2];
            let mut nok = 0usize;
            for ch in 0..nch {
                if network > 0 {
                    let chst = &mut self.channels[ch];
                    let fastfix = chst
                        .bank
                        .fastfix
                        .get(network as usize)
                        .copied()
                        .unwrap_or(false);
                    let mut corr = mrtk_clas::corr::bank_get_close_realtime(
                        &chst.bank, obs_time, network, fastfix,
                    );
                    if corr.is_none() {
                        corr = mrtk_clas::corr::bank_get_close_realtime(
                            &chst.bank,
                            chst.l6.time,
                            network,
                            fastfix,
                        );
                    }
                    let Some(corr) = corr else {
                        continue;
                    };
                    chst.current = corr;
                    let current = chst.current.clone();
                    check_grid_status(chst, &current);
                }
                chok[ch] = true;
                nok += 1;
            }
            if nok == 0 {
                if !self.backup_valid_multi(obs_time, nch) {
                    return false;
                }
                self.restore_backup_multi(obs_time, nch);
            } else {
                let shared_grid = self.channels.first().map(|ch| ch.grid).unwrap_or_default();
                self.backup_current_multi(shared_grid, nch);
                for (ch, ok) in chok.iter().enumerate().take(nch) {
                    if !ok {
                        mrtk_clas::dispatch::clear_current(&mut self.channels[ch]);
                    }
                }
            }
        }

        let mut any = false;
        for ch in 0..nch {
            let corr = self.channels[ch].current.clone();
            if corr.in_use {
                any = true;
            }
            apply_clas_global(&mut self.nav_ssr_ch, &corr, ch);
        }
        any
    }

    /// causal decode loop of apps/ssr2obs: consume bytes only while the
    /// decoded CSSR reference time is behind the output epoch, refresh global
    /// SSR on subtype 10, then run the unknown-network bootstrap scan at the
    /// L6 buffer time. This deliberately differs from postpos's lookahead
    /// correction-boundary scheduler.
    pub fn update_ssr2obs(&mut self, time: Gtime) {
        if time.sec != 0 && !week_ref_isset(&self.channels) {
            set_week_ref(&mut self.channels, time.gpst_week());
        }
        let obs_unix = unix_time(time);
        for ch in 0..CLAS_CH_NUM {
            if self.plan.files[ch].is_empty() {
                continue;
            }
            if !self.plan.seq_on {
                let (path, _) = crate::postpos::reppath_time(&self.plan.files[ch], time, "", "");
                if path != self.paths[ch] {
                    self.paths[ch] = path.clone();
                    self.fps[ch] = File::open(&path).ok();
                }
                if self.fps[ch].is_none() {
                    continue;
                }
            }

            loop {
                if self.channels[ch].l6.time >= obs_unix + 1e-3 {
                    break;
                }
                let anchor = week_ref_anchor(&self.channels[1 - ch]);
                let ret = if self.plan.seq_on {
                    Self::input_seq_once(&mut self.channels[ch], &mut self.plan.seqs[ch], anchor)
                } else {
                    let Some(fp) = self.fps[ch].as_mut() else {
                        break;
                    };
                    Self::input_file_once(&mut self.channels[ch], fp, anchor)
                };
                if ret < -1 {
                    break;
                }
                if ret == 10 && self.channels[ch].grid.network > 0 {
                    let chst = &mut self.channels[ch];
                    let network = chst.grid.network;
                    let fastfix = chst
                        .bank
                        .fastfix
                        .get(network as usize)
                        .copied()
                        .unwrap_or(false);
                    /* fidelity: upstream postpos/rtkpos and realtime share the
                    same unshifted clas_bank_get_close retrieval chain. The plain
                    Rust bank_get_close wrapper is a legacy vintage experiment. */
                    if let Some(corr) = mrtk_clas::corr::bank_get_close_realtime(
                        &chst.bank,
                        chst.l6.time,
                        network,
                        fastfix,
                    ) {
                        chst.current = corr.clone();
                        check_grid_status(chst, &corr);
                        apply_clas_global(&mut self.nav_ssr_ch, &corr, ch);
                    }
                }
            }

            if self.channels[ch].grid.network <= 0 && self.channels[ch].bank.in_use {
                for net in 1..mrtk_clas::griddef::CLAS_MAX_NETWORK as i32 {
                    let fastfix = self.channels[ch]
                        .bank
                        .fastfix
                        .get(net as usize)
                        .copied()
                        .unwrap_or(false);
                    if let Some(corr) = mrtk_clas::corr::bank_get_close_realtime(
                        &self.channels[ch].bank,
                        self.channels[ch].l6.time,
                        net,
                        fastfix,
                    ) {
                        check_grid_status(&mut self.channels[ch], &corr);
                        apply_clas_global(&mut self.nav_ssr_ch, &corr, ch);
                    }
                }
            }
        }
    }

    /// fidelity: update_clas — initialize the week reference once, open/swap
    /// keyword files, read through the correction set whose mask time reaches
    /// the observation epoch and stop at the next future mask boundary, then
    /// refresh grid status and bootstrap network scan state. Returns the
    /// channel numbers that have an open/assigned source; positioning decides
    /// whether the correction bank is usable.
    pub fn update(&mut self, time: Gtime) -> Vec<usize> {
        if time.sec != 0 && !week_ref_isset(&self.channels) {
            set_week_ref(&mut self.channels, time.gpst_week());
        }
        let obs_unix = unix_time(time);
        let mut active = Vec::new();
        for ch in 0..CLAS_CH_NUM {
            if self.plan.files[ch].is_empty() {
                continue;
            }
            if !self.plan.seq_on {
                let (path, _) = crate::postpos::reppath_time(&self.plan.files[ch], time, "", "");
                if path != self.paths[ch] {
                    self.paths[ch] = path.clone();
                    self.fps[ch] = File::open(&path).ok();
                }
                if self.fps[ch].is_none() {
                    continue;
                }
            }

            loop {
                if self.channels[ch].l6.subtype == CSSR_TYPE_MASK
                    && self.channels[ch].l6.time > obs_unix
                    && Self::has_orbit_bank(&self.channels[ch])
                {
                    break;
                }
                let anchor = week_ref_anchor(&self.channels[1 - ch]);
                let ret = if self.plan.seq_on {
                    Self::input_seq_once(&mut self.channels[ch], &mut self.plan.seqs[ch], anchor)
                } else {
                    let Some(fp) = self.fps[ch].as_mut() else {
                        break;
                    };
                    Self::input_file_once(&mut self.channels[ch], fp, anchor)
                };
                if ret < -1 {
                    break;
                }
            }
            check_grid_status_time(&mut self.channels[ch], obs_unix);

            if self.channels[ch].grid.network <= 0 && self.channels[ch].bank.in_use {
                for net in 1..mrtk_clas::griddef::CLAS_MAX_NETWORK as i32 {
                    let fastfix = self.channels[ch]
                        .bank
                        .fastfix
                        .get(net as usize)
                        .copied()
                        .unwrap_or(false);
                    if let Some(corr) = mrtk_clas::corr::bank_get_close_realtime(
                        &self.channels[ch].bank,
                        obs_unix,
                        net,
                        fastfix,
                    ) {
                        check_grid_status(&mut self.channels[ch], &corr);
                        apply_clas_global(&mut self.nav_ssr_ch, &corr, ch);
                    }
                }
            }
            active.push(ch);
        }
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mrtk_core::time::epoch2time;
    use std::path::Path;

    fn runtime_2019239() -> PostClasRuntime {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-ppprtk/tests");
        let grid_text = std::fs::read_to_string(dir.join("clas_grid.def")).unwrap();
        let grid = mrtk_clas::griddef::read_grid_def(&grid_text).unwrap();
        let plan = ClasInputPlan {
            seq_on: false,
            files: [
                dir.join("2019239Q.l6").to_string_lossy().into_owned(),
                String::new(),
            ],
            seqs: vec![
                mrtk_clas::l6seq::L6Seq::default(),
                mrtk_clas::l6seq::L6Seq::default(),
            ],
        };
        PostClasRuntime::new(plan, grid)
    }

    #[test]
    fn prepare_corrections_matches_upstream_real_retrieval_matrix() {
        const EXPECTED: &[(f64, i32, usize, f64, f64, f64, f64, usize, u8, f64)] = &[
            (
                0.0,
                7,
                4,
                1566921600.0,
                1566921600.0,
                1566921615.0,
                1566921630.0,
                13,
                85,
                -1.165,
            ),
            (
                1.0,
                7,
                4,
                1566921600.0,
                1566921600.0,
                1566921615.0,
                1566921630.0,
                13,
                85,
                -1.165,
            ),
            (
                15.0,
                7,
                4,
                1566921600.0,
                1566921615.0,
                1566921615.0,
                1566921630.0,
                13,
                85,
                -1.165,
            ),
            (
                29.0,
                7,
                4,
                1566921600.0,
                1566921625.0,
                1566921615.0,
                1566921630.0,
                13,
                85,
                -1.165,
            ),
            (
                30.0,
                7,
                4,
                1566921630.0,
                1566921630.0,
                1566921615.0,
                1566921660.0,
                13,
                85,
                -1.165,
            ),
            (
                31.0,
                7,
                4,
                1566921630.0,
                1566921630.0,
                1566921615.0,
                1566921660.0,
                13,
                85,
                -1.165,
            ),
            (
                60.0,
                7,
                4,
                1566921660.0,
                1566921660.0,
                1566921645.0,
                1566921690.0,
                13,
                85,
                -1.191,
            ),
            (
                300.0,
                7,
                4,
                1566921900.0,
                1566921900.0,
                1566921885.0,
                1566921930.0,
                15,
                85,
                -1.161,
            ),
            (
                600.0,
                7,
                4,
                1566922200.0,
                1566922200.0,
                1566922185.0,
                1566922230.0,
                15,
                85,
                -1.213,
            ),
            (
                1800.0,
                7,
                4,
                1566923400.0,
                1566923400.0,
                1566923385.0,
                1566923430.0,
                15,
                85,
                -1.173,
            ),
        ];
        let mut rt = runtime_2019239();
        let base = epoch2time(&[2019.0, 8.0, 27.0, 16.0, 0.0, 0.0]);
        let pos_llh = [36.10363345f64.to_radians(), 140.0864860f64.to_radians()];
        for &(off, net, gridnum, orbit, clock, trop, l6time, upd, disc14, pb14) in EXPECTED {
            let time = base.timeadd(off);
            rt.update(time);
            let unix = time.sec as f64 + time.frac;
            assert!(rt.prepare_corrections(pos_llh, unix, 1, 1000), "off={off}");
            let ch = &rt.channels[0];
            assert_eq!(ch.grid.network, net, "off={off} network");
            assert_eq!(ch.grid.num, gridnum, "off={off} gridnum");
            assert!(ch.current.in_use, "off={off} correction use");
            assert_eq!(ch.current.orbit_time, orbit, "off={off} orbit");
            assert_eq!(ch.current.clock_time, clock, "off={off} clock");
            assert_eq!(ch.current.trop_time, trop, "off={off} trop");
            assert_eq!(ch.l6.time, l6time, "off={off} l6 boundary");
            assert_eq!(
                rt.nav_ssr_ch.iter().filter(|s| s.update != 0).count(),
                upd,
                "off={off} updated ssr count"
            );
            assert_eq!(ch.current.discnt[13][0], disc14, "off={off} disc14");
            assert!(
                (ch.current.pbias[13][0] - pb14).abs() < 1e-12,
                "off={off} pb14"
            );
        }
    }

    #[test]
    fn prepare_corrections_matches_upstream_first_epoch_snapshot() {
        let mut rt = runtime_2019239();
        let time = epoch2time(&[2019.0, 8.0, 27.0, 16.0, 0.0, 0.0]);
        rt.update(time);
        let pos_llh = [36.10363345f64.to_radians(), 140.0864860f64.to_radians()];
        let unix = time.sec as f64 + time.frac;
        assert!(rt.prepare_corrections(pos_llh, unix, 1, 1000));
        let ch = &rt.channels[0];
        assert_eq!(ch.grid.network, 7);
        assert_eq!(ch.grid.num, 4);
        assert!(ch.current.in_use);
        assert!((ch.current.deph0[13] - (-0.3104)).abs() < 1e-12);
        assert!((ch.current.deph1[13] - (0.6976)).abs() < 1e-12);
        assert!((ch.current.deph2[13] - (0.3968)).abs() < 1e-12);
        assert!((ch.current.c0[13] - (-0.1536)).abs() < 1e-12);
        assert!((ch.current.cbias[13][0] - (0.0)).abs() < 1e-12);
        assert!((ch.current.pbias[13][0] - (-1.165)).abs() < 1e-12);
        assert_eq!(ch.current.discnt[13][0], 85);
        assert_eq!(ch.current.smode[13][1], 20);
        assert!((ch.current.cbias[13][1] - 0.760).abs() < 1e-12);
        assert!((ch.current.pbias[13][1] + 1.495).abs() < 1e-12);
        assert_eq!(ch.current.discnt[13][1], 85);
        let sat26 = [
            (1, 0.0, 4.377, 119u8),
            (18, 0.340, 6.187, 119),
            (20, 0.720, 6.126, 119),
            (26, -0.620, -4.143, 119),
        ];
        for (j, (mode, cbias, pbias, disc)) in sat26.iter().enumerate() {
            assert_eq!(ch.current.smode[25][j], *mode, "sat26 mode slot {j}");
            assert!(
                (ch.current.cbias[25][j] - cbias).abs() < 1e-12,
                "sat26 cbias slot {j}"
            );
            assert!(
                (ch.current.pbias[25][j] - pbias).abs() < 1e-12,
                "sat26 pbias slot {j}"
            );
            assert_eq!(ch.current.discnt[25][j], *disc, "sat26 disc slot {j}");
        }
        assert!((ch.current.stec[0].data[0].iono - (-0.5355314)).abs() < 1e-6);
        assert!((ch.current.zwd[0].data.unwrap().zwd - 0.244).abs() < 1e-6);
        assert_eq!(ch.current.orbit_time, 1566921600.0);
        assert_eq!(ch.current.clock_time, 1566921600.0);
        assert_eq!(ch.current.trop_time, 1566921615.0);
        assert_eq!(ch.l6.time, 1566921630.0);
        let updsats: Vec<usize> = rt
            .nav_ssr_ch
            .iter()
            .enumerate()
            .filter(|(_, s)| s.update != 0)
            .map(|(i, _)| i + 1)
            .collect();
        assert_eq!(
            updsats,
            vec![14, 16, 25, 26, 29, 31, 32, 66, 86, 89, 96, 97, 98],
            "upstream clas_update_global satellites at the first epoch"
        );
    }

    #[test]
    fn update_clas_matches_upstream_post_boundary_schedule_on_real_l6() {
        // upstream b9bf direct C probe on the same committed L6/grid inputs,
        // driving clas_input_cssrf + clas_check_grid_status_time exactly as
        // update_clas does; committed regression oracle, not generated data.
        const EXPECTED: &[(f64, i32, f64, usize, usize, usize, i32)] = &[
            (0.0, 1, 30.0, 2, 12, 6, 211),
            (30.0, 1, 30.0, 4, 24, 12, 211),
            (60.0, 1, 30.0, 6, 32, 18, 211),
            (120.0, 1, 30.0, 10, 32, 30, 211),
            (300.0, 1, 30.0, 22, 32, 32, 211),
            (600.0, 1, 30.0, 32, 32, 32, 196),
            (1800.0, 1, 30.0, 32, 32, 32, 211),
        ];
        let mut rt = runtime_2019239();
        let base = epoch2time(&[2019.0, 8.0, 27.0, 16.0, 0.0, 0.0]);
        for &(off, subtype, dt, orbits, clocks, trop, stats) in EXPECTED {
            let time = base.timeadd(off);
            rt.update(time);
            let ch = &rt.channels[0];
            let actual = (
                ch.l6.subtype,
                ch.l6.time - (time.sec as f64 + time.frac),
                ch.bank.orbits.iter().filter(|e| e.in_use).count(),
                ch.bank.clocks.iter().filter(|e| e.in_use).count(),
                ch.bank.trop.iter().filter(|e| e.in_use).count(),
                ch.grid_stat
                    .iter()
                    .map(|v| v.iter().sum::<i32>())
                    .sum::<i32>(),
            );
            assert_eq!(
                actual,
                (subtype, dt, orbits, clocks, trop, stats),
                "upstream post update_clas boundary at +{off}s"
            );
        }
    }
}
