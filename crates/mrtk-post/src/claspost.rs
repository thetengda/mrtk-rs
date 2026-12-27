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
            if decode_available_with_anchor(ch, 0, anchor) > 0 {
                return 1;
            }
            let mut b = [0u8; 1];
            match fp.read(&mut b) {
                Ok(1) => {
                    if feed_byte_with_anchor(ch, b[0], 0, anchor) > 0 {
                        return 1;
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
            if decode_available_with_anchor(ch, 0, anchor) > 0 {
                return 1;
            }
            let Some(data) = seq.getc() else {
                return -2;
            };
            if feed_byte_with_anchor(ch, data, 0, anchor) > 0 {
                return 1;
            }
        }
        0
    }

    fn has_orbit_bank(ch: &ChannelState) -> bool {
        ch.bank.orbits.iter().any(|orbit| orbit.in_use)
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
                    if let Some(corr) = mrtk_clas::corr::bank_get_close(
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
