//! fidelity: rtksvrthread input/decode lanes — byte accumulation, decoderaw,
//! update_obs/update_eph/update_ssr. Correction-service positioning consumption,
//! HAS/B2B routing and the remaining console/output lanes are later P2/P3 lanes.

use crate::svr::{RtkSvr, MAXOBSBUF, MAXSAT, NSATGLO};
use mrtk_core::time::Gtime;
use mrtk_nav::satpos::{satsys, NavSys};
use mrtk_rcv::{
    STRFMT_BINEX, STRFMT_CLAS, STRFMT_CRES, STRFMT_DGS, STRFMT_JAVAD, STRFMT_L6E, STRFMT_OEM3,
    STRFMT_OEM4, STRFMT_QGC, STRFMT_RTCM2, STRFMT_RTCM3, STRFMT_SEPT, STRFMT_SS2, STRFMT_UBX,
};
use mrtk_rtcm::msm::{Obs, Obsd, MAXOBS};
use mrtk_stream::stream::{strgettime, strread, strwrite};

const DTTOL: f64 = 0.025;

/// fidelity: l6_container — receiver-native formats whose ret=10/16 are whole
/// L6 frames awaiting service redirection rather than decoded SSR messages
fn l6_container(format: i32) -> bool {
    matches!(format, STRFMT_UBX | STRFMT_SEPT | STRFMT_DGS | STRFMT_QGC)
}

fn navsys_bit(sat: i32) -> i32 {
    match satsys(sat).0 {
        NavSys::Gps => 0x01,
        NavSys::Sbs => 0x02,
        NavSys::Glo => 0x04,
        NavSys::Gal => 0x08,
        NavSys::Qzs => 0x10,
        NavSys::Cmp => 0x20,
        NavSys::Irn => 0x40,
    }
}

/// fidelity: sortobs/cmpobs — time within DTTOL ties, then receiver, then sat
pub fn sortobs(obs: &mut Obs) {
    obs.data[..obs.n].sort_by(|a, b| {
        let tt = a.time.timediff(&b.time);
        if tt.abs() > DTTOL {
            return if tt < 0.0 {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        a.rcv.cmp(&b.rcv).then_with(|| a.sat.cmp(&b.sat))
    });
}

impl RtkSvr {
    /// fidelity: the input-stream read portion of rtksvrthread. Bytes are
    /// appended after nb[i], mirrored to the log stream, and copied into the
    /// peek buffer. Returns the byte counts read from the three inputs.
    pub fn read_inputs(&mut self) -> [i32; 3] {
        let mut reads = [0; 3];
        for i in 0..3 {
            let start = self.nb[i].max(0) as usize;
            if start >= self.buff[i].len() {
                continue;
            }
            let (inputs, logs) = self.stream.split_at_mut(i + 5);
            let input = &mut inputs[i];
            let log = &mut logs[0];
            let n = strread(input, &mut self.buff[i][start..]);
            if n <= 0 {
                continue;
            }
            let nusize = n as usize;
            strwrite(log, &self.buff[i][start..start + nusize]);
            self.nb[i] += n;
            let room = (self.buffsize as usize).saturating_sub(self.npb[i].max(0) as usize);
            let npeek = nusize.min(room).min(
                self.pbuf[i]
                    .len()
                    .saturating_sub(self.npb[i].max(0) as usize),
            );
            if npeek > 0 {
                let dst = self.npb[i].max(0) as usize;
                self.pbuf[i][dst..dst + npeek].copy_from_slice(&self.buff[i][start..start + npeek]);
                self.npb[i] += npeek as i32;
            }
            reads[i] = n;
        }
        reads
    }

    /// One synchronous turn of the rtksvrthread input/decode pipeline: drain
    /// all input streams, mirror logs/peek buffers, then decode all queued
    /// bytes. The autonomous thread and positioning scheduler build on this
    /// same primitive rather than carrying a second decode path.
    pub fn process_inputs_once(&mut self) -> [usize; 3] {
        self.read_inputs();
        [self.decoderaw(0), self.decoderaw(1), self.decoderaw(2)]
    }

    /// fidelity: rover-epoch scheduling lane of rtksvrthread — concatenate one
    /// rover epoch with the newest base epoch into the double-width working
    /// observation buffer consumed by rtkpos. Empty rover epochs are visible
    /// to the caller but contain no rows, matching upstream's skip guard.
    pub fn merged_epoch(&self, rover_epoch: usize) -> Obs {
        let mut obs = Obs {
            n: 0,
            data: vec![Obsd::default(); MAXOBS * 2],
        };
        if rover_epoch >= MAXOBSBUF {
            return obs;
        }
        let rover = &self.obs[rover_epoch];
        for &data in rover.data.iter().take(rover.n.min(MAXOBS * 2)) {
            obs.data[obs.n] = data;
            obs.n += 1;
        }
        let base = &self.obs[MAXOBSBUF];
        for &data in base.data.iter().take(base.n) {
            if obs.n >= MAXOBS * 2 {
                break;
            }
            obs.data[obs.n] = data;
            obs.n += 1;
        }
        obs
    }

    /// fidelity: update_obs — filter excluded/disabled satellites, stamp rcv,
    /// store one epoch in the ring and sort it. `iobs` is the epoch slot of
    /// this decoder pass, exactly as upstream passes the pre-increment fobs.
    pub fn update_obs(&mut self, obs: &Obs, index: usize, iobs: usize) {
        if iobs < MAXOBSBUF {
            let mut n = 0usize;
            let cell_index = index * MAXOBSBUF + iobs;
            for &src in obs.data.iter().take(obs.n) {
                let mut data = src;
                let sat = data.sat;
                if !(1..=MAXSAT as i32).contains(&sat) {
                    continue;
                }
                if self.prcopt.exsats[(sat - 1) as usize] == 1
                    || navsys_bit(sat) & self.prcopt.navsys == 0
                {
                    continue;
                }
                data.rcv = index as i32 + 1;
                self.obs[cell_index].data[n] = data;
                n += 1;
            }
            self.obs[cell_index].n = n;
            sortobs(&mut self.obs[cell_index]);
        }
        self.nmsg[index][0] += 1;
    }

    /* upstream nav.eph/geph are pointers into the rtksvr-owned allocation. Rust
    keeps the fixed rtksvr layout for fidelity but must mirror it into the
    dynamic Nav facade consumed by the positioning engines. */
    fn refresh_nav_tables(&mut self) {
        self.nav.eph = self.nav_eph.clone();
        self.nav.geph = self.nav_geph.clone();
    }

    /// fidelity: update_eph — current/previous ephemeris set replacement.
    /// GLONASS raw-side navigation storage is still an upstream-port gap, so
    /// the GLO lane currently applies to RTCM inputs only.
    pub fn update_eph(&mut self, ephsat: i32, ephset: usize, index: usize) {
        if !(1..=MAXSAT as i32).contains(&ephsat) {
            self.nmsg[index][1] += 1;
            return;
        }
        let (sys, prn) = satsys(ephsat);
        if sys != NavSys::Glo {
            if self.navsel == 0 || self.navsel == index as i32 + 1 {
                let src_idx = (ephsat - 1) as usize + MAXSAT * ephset;
                let cur = (ephsat - 1) as usize + MAXSAT * ephset;
                let prev = (ephsat - 1) as usize + MAXSAT * (2 + ephset);
                let rtcm_format = matches!(self.format[index], STRFMT_RTCM2 | STRFMT_RTCM3);
                let received = if rtcm_format {
                    self.rtcm[index].nav_eph.get(src_idx).copied()
                } else {
                    self.raw[index].nav_eph.get(src_idx).copied()
                };
                if let Some(eph1) = received {
                    let eph2 = self.nav_eph[cur];
                    let eph3 = self.nav_eph[prev];
                    if eph2.ttr.sec == 0
                        || (eph1.iode != eph3.iode && eph1.iode != eph2.iode)
                        || (eph1.toe.timediff(&eph3.toe) != 0.0
                            && eph1.toe.timediff(&eph2.toe) != 0.0)
                        || (eph1.toc.timediff(&eph3.toc) != 0.0
                            && eph1.toc.timediff(&eph2.toc) != 0.0)
                    {
                        self.nav_eph[prev] = eph2;
                        self.nav_eph[cur] = eph1;
                        self.refresh_nav_tables();
                    }
                }
            }
            self.nmsg[index][1] += 1;
        } else {
            if self.navsel == 0 || self.navsel == index as i32 + 1 {
                let rtcm_format = matches!(self.format[index], STRFMT_RTCM2 | STRFMT_RTCM3);
                let src_idx = (prn - 1) as usize;
                let received = if rtcm_format {
                    self.rtcm[index].nav_geph.get(src_idx).copied()
                } else {
                    self.raw[index].nav_geph.get(src_idx).copied()
                };
                if let Some(geph1) = received {
                    let cur = (prn - 1) as usize;
                    let prev = cur + NSATGLO;
                    let geph2 = self.nav_geph[cur];
                    let geph3 = self.nav_geph[prev];
                    if geph2.tof.sec == 0 || (geph1.iode != geph3.iode && geph1.iode != geph2.iode)
                    {
                        self.nav_geph[prev] = geph2;
                        self.nav_geph[cur] = geph1;
                        self.refresh_nav_tables();
                    }
                }
            }
            self.nmsg[index][6] += 1;
        }
    }

    /// upstream rtksvr_ssr_applicable ownership gate. HAS/B2B/PVS own the
    /// shared correction table for their correction modes; when CLAS exists it
    /// owns both MADOCA ret15 and raw-L6E ret10 so update_ssr must not overwrite
    /// nav.ssr_ch[0].
    pub fn rtksvr_ssr_applicable(&self, index: usize, ret: i32) -> bool {
        if matches!(self.prcopt.correction, 4 | 5 | 7) {
            return false;
        }
        if self.clas.is_none() {
            return true;
        }
        if ret == 15 {
            return false;
        }
        !(ret == 10 && self.format[index] == STRFMT_L6E)
    }

    /// Rust representation adaptation for upstream's shared ssr_t. The receiver
    /// MADOCA decoder carries two extra observation-code slots and yaw fields;
    /// the navigation table is the 70-code subset consumed by positioning.
    fn mcssr_to_nav_ssr(src: &mrtk_rcv::mcssr::Ssr) -> mrtk_nav::has::Ssr {
        let mut dst = mrtk_nav::has::Ssr {
            t0: src.t0,
            udi: src.udi,
            iod: src.iod,
            iode: src.iode,
            deph: src.deph,
            ddeph: src.ddeph,
            dclk: src.dclk,
            ura: src.ura,
            update: src.update as u8,
            ..Default::default()
        };
        for k in 0..mrtk_nav::has::MAXCODE {
            dst.cbias[k] = src.cbias[k];
            dst.pbias[k] = src.pbias[k] as f64;
            dst.vcbias[k] = src.vcbias[k];
            dst.vpbias[k] = src.vpbias[k];
            dst.discnt[k] = src.discnt[k];
        }
        dst
    }

    fn update_ssr_store(
        nav_eph: &[mrtk_nav::eph::Eph],
        nav_geph: &[mrtk_nav::eph::Geph],
        nav_ssr: &mut [mrtk_nav::has::Ssr],
        input_ssr: &mut [mrtk_rcv::mcssr::Ssr],
    ) {
        for i in 0..MAXSAT.min(input_ssr.len()).min(nav_ssr.len()) {
            if input_ssr[i].update == 0 {
                continue;
            }
            if input_ssr[i].iod[0] != input_ssr[i].iod[1] {
                continue;
            }
            input_ssr[i].update = 0;
            let sat = i as i32 + 1;
            let (sys, prn) = satsys(sat);
            let iode = input_ssr[i].iode;
            let eph_matches = match sys {
                NavSys::Gps | NavSys::Gal | NavSys::Qzs => {
                    nav_eph.get(i).is_some_and(|eph| eph.iode == iode)
                        || nav_eph
                            .get(i + MAXSAT * 2)
                            .is_some_and(|eph| eph.iode == iode)
                }
                NavSys::Glo => {
                    let gi = (prn - 1).max(0) as usize;
                    nav_geph.get(gi).is_some_and(|eph| eph.iode == iode)
                        || nav_geph
                            .get(gi + NSATGLO)
                            .is_some_and(|eph| eph.iode == iode)
                }
                _ => true,
            };
            if !eph_matches {
                continue;
            }
            nav_ssr[i] = Self::mcssr_to_nav_ssr(&input_ssr[i]);
        }
    }

    /// fidelity: update_ssr — copy consistent input-side SSR corrections to
    /// nav.ssr_ch[0] after the broadcast-IODE gate, consuming each update flag.
    /// RTCM SSR decode remains a separate upstream-port gap, but the message
    /// counter semantics are preserved here.
    pub fn update_ssr(&mut self, index: usize) {
        match self.format[index] {
            STRFMT_UBX => Self::update_ssr_store(
                &self.nav_eph,
                &self.nav_geph,
                &mut self.nav_ssr_ch,
                &mut self.ubx[index].raw.ssr,
            ),
            STRFMT_DGS => Self::update_ssr_store(
                &self.nav_eph,
                &self.nav_geph,
                &mut self.nav_ssr_ch,
                &mut self.dgs[index].ssr,
            ),
            STRFMT_QGC => Self::update_ssr_store(
                &self.nav_eph,
                &self.nav_geph,
                &mut self.nav_ssr_ch,
                &mut self.qgc[index].ssr,
            ),
            STRFMT_L6E => Self::update_ssr_store(
                &self.nav_eph,
                &self.nav_geph,
                &mut self.nav_ssr_ch,
                &mut self.l6e[index].ssr,
            ),
            STRFMT_RTCM2 | STRFMT_RTCM3 => {}
            _ => Self::update_ssr_store(
                &self.nav_eph,
                &self.nav_geph,
                &mut self.nav_ssr_ch,
                &mut self.raw[index].ssr,
            ),
        }
        self.nmsg[index][7] += 1;
    }

    /// server-scoped Rust adaptation of upstream decoderaw's once-only
    /// init_mcssr(rtcm[0].time). All independent input-owned decoder stores are
    /// anchored together so a restart cannot leak a stale week reference.
    fn initialize_mcssr_week_ref(&mut self) {
        if self.mcssr_init || self.rtcm[0].time.sec == 0 {
            return;
        }
        let gt = self.rtcm[0].time;
        for i in 0..3 {
            mrtk_rcv::mcssr::init_mcssr(&mut self.raw[i].mcssr, gt);
            mrtk_rcv::mcssr::init_mcssr(&mut self.ubx[i].raw.mcssr, gt);
            mrtk_rcv::mcssr::init_mcssr(&mut self.dgs[i].mcssr, gt);
            mrtk_rcv::mcssr::init_mcssr(&mut self.qgc[i].mcssr, gt);
            mrtk_rcv::mcssr::init_mcssr(&mut self.l6e[i].mc, gt);
        }
        self.mcssr_init = true;
    }

    fn unix_to_gtime(t: f64) -> Gtime {
        let sec = t.floor() as i64;
        Gtime {
            sec,
            frac: t - sec as f64,
        }
    }

    /// fidelity: clas_update_global — apply an assembled CLAS correction
    /// snapshot to nav.ssr_ch[ch]. Local STEC/ZWD data intentionally remain in
    /// the snapshot/channel context; this table carries orbit/clock/bias.
    pub fn update_clas_global(&mut self, corr: &mrtk_clas::corr::ClasCorr, ch: usize) {
        const NAV_MAXCODE: usize = mrtk_nav::has::MAXCODE;
        const CORR_MAXCODE: usize = mrtk_clas::ssr::MAXCODE;
        for sat in 1..=MAXSAT as i32 {
            let ci = (sat - 1) as usize;
            let si = ch * MAXSAT + ci;
            let ssr = &mut self.nav_ssr_ch[si];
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
                ssr.t0[4] = Self::unix_to_gtime(corr.time[ci][4]);
                ssr.t0[5] = Self::unix_to_gtime(corr.time[ci][5]);
            } else {
                ssr.t0[4] = Gtime::default();
                ssr.t0[5] = Gtime::default();
            }
            if corr.prn[ci][0] != 0 {
                ssr.t0[0] = Self::unix_to_gtime(corr.time[ci][0]);
                ssr.udi[0] = corr.udi[ci][0];
                ssr.iod[0] = corr.iod[ci][0];
                ssr.iode = corr.iode[ci];
                ssr.deph = [corr.deph0[ci], corr.deph1[ci], corr.deph2[ci]];
                ssr.ddeph = [0.0; 3];
            } else {
                ssr.t0[0] = Gtime::default();
            }
            if corr.prn[ci][1] != 0 {
                ssr.t0[1] = Self::unix_to_gtime(corr.time[ci][1]);
                ssr.udi[1] = corr.udi[ci][1];
                ssr.iod[1] = corr.iod[ci][1];
                ssr.dclk = [corr.c0[ci], 0.0, 0.0];
                ssr.update = 1;
            } else {
                ssr.t0[1] = Gtime::default();
            }
        }
        self.clas_facility[ch] = corr.facility;
    }

    /// select and store CLAS grid interpolation state at a rover position. The
    /// candidate scan reads both channels; realtime positioning requests channel
    /// 0 because upstream uses grid[0] as the shared positioning grid. Other
    /// channel grid slots remain decoder-owned state.
    pub fn select_clas_grid(&mut self, ch: usize, pos_llh: [f64; 2], gridsel: i32) -> usize {
        let Some(channels) = self.clas.as_mut() else {
            return 0;
        };
        if ch >= channels.len() {
            return 0;
        }
        let mut grid = channels[ch].grid;
        let n = mrtk_clas::gridsel::select_grid(channels, &mut grid, pos_llh, gridsel);
        if n > 0 {
            channels[ch].grid = grid;
        }
        n
    }

    /// clone the rover-epoch correction/grid snapshot prepared by
    /// `prepare_clas_corrections`; positioning consumes a stable copy while the
    /// input thread's decoder state remains authoritative. Correction data are
    /// channel-owned, while the grid is upstream's shared realtime grid[0].
    pub fn clas_correction_snapshot(
        &self,
        ch: usize,
    ) -> Option<(mrtk_clas::corr::ClasCorr, mrtk_clas::gridsel::ClasGrid)> {
        let chst = self.clas.as_ref()?.get(ch)?;
        if !chst.current.in_use {
            return None;
        }
        // positioning uses upstream's shared grid object (grid[0]) for every
        // correction channel. Channel-specific grid state remains decoder-owned.
        let shared_grid = self.clas.as_ref()?.first()?.grid;
        Some((chst.current.clone(), shared_grid))
    }

    fn clas_backup_valid_multi(&self, obs_time: f64, nch: usize) -> bool {
        self.clas
            .as_ref()
            .map(|channels| {
                channels
                    .iter()
                    .take(nch)
                    .any(|ch| mrtk_clas::dispatch::backup_valid(ch, obs_time))
            })
            .unwrap_or(false)
    }

    fn restore_clas_backup_multi(&mut self, obs_time: f64, nch: usize) {
        let Some(channels) = self.clas.as_mut() else {
            return;
        };
        let mut shared_grid = channels.first().map(|ch| ch.grid).unwrap_or_default();
        for ch in channels.iter_mut().take(nch) {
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
        if let Some(first) = channels.first_mut() {
            first.grid = shared_grid;
        }
    }

    fn backup_clas_current_multi(&mut self, grid: mrtk_clas::gridsel::ClasGrid, nch: usize) {
        if let Some(channels) = self.clas.as_mut() {
            for ch in channels.iter_mut().take(nch) {
                ch.backup = ch.current.clone();
                ch.backup_grid = grid;
            }
        }
    }

    /// fidelity: the multi-channel correction-fetch prologue of ppp_rtk_pos.
    /// Grid selection is shared across channels; retrieval is ORed across the
    /// active channels, merge-silent sources are skipped, failed channels are
    /// cleared only after the successful snapshots have been backed up, and a
    /// short-gap backup bridge is used only when no channel can supply a fresh
    /// snapshot. Returns false for the upstream early-return cases, in which
    /// stale current snapshots must not be consumed.
    pub fn prepare_clas_corrections(
        &mut self,
        pos_llh: [f64; 2],
        obs_time: f64,
        nch: usize,
        merge: bool,
    ) -> bool {
        if nch == 0 || self.clas.is_none() {
            return false;
        }
        let nch = nch.min(2);
        let nn = self.select_clas_grid(0, pos_llh, 0);
        let mut use_backup = false;
        if nn == 0 {
            if !self.clas_backup_valid_multi(obs_time, nch) {
                return false;
            }
            self.restore_clas_backup_multi(obs_time, nch);
            use_backup = true;
        }

        if !use_backup {
            let now = Self::unix_to_gtime(obs_time);
            let silent = [
                merge && mrtk_clas::route::clas_l6_silent(&self.clas_router, 0, now),
                merge && mrtk_clas::route::clas_l6_silent(&self.clas_router, 1, now),
            ];
            let network = self
                .clas
                .as_ref()
                .and_then(|channels| channels.first())
                .map(|ch| ch.grid.network)
                .unwrap_or(0);
            let mut chok = [false; 2];
            let mut nok = 0usize;
            if let Some(channels) = self.clas.as_mut() {
                for ch in 0..nch.min(channels.len()) {
                    if silent[ch] {
                        continue;
                    }
                    if network > 0 {
                        let chst = &mut channels[ch];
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
                        mrtk_clas::dispatch::check_grid_status(chst, &current);
                    }
                    chok[ch] = true;
                    nok += 1;
                }
            }
            if nok == 0 {
                if !self.clas_backup_valid_multi(obs_time, nch) {
                    return false;
                }
                self.restore_clas_backup_multi(obs_time, nch);
            } else {
                let shared_grid = self
                    .clas
                    .as_ref()
                    .and_then(|channels| channels.first())
                    .map(|ch| ch.grid)
                    .unwrap_or_default();
                self.backup_clas_current_multi(shared_grid, nch);
                if let Some(channels) = self.clas.as_mut() {
                    for (ch, ok) in chok.iter().enumerate().take(nch.min(channels.len())) {
                        if !ok {
                            mrtk_clas::dispatch::clear_current(&mut channels[ch]);
                        }
                    }
                }
            }
        }

        let mut currents = Vec::new();
        if let Some(channels) = self.clas.as_ref() {
            for (ch, chst) in channels.iter().enumerate().take(nch) {
                currents.push((ch, chst.current.clone()));
            }
        }
        let mut any = false;
        for (ch, corr) in currents {
            if corr.in_use {
                any = true;
            }
            self.update_clas_global(&corr, ch);
        }
        any
    }

    /// single-channel compatibility wrapper for the upstream l6mrg=0 lane
    pub fn prepare_clas_correction(&mut self, ch: usize, pos_llh: [f64; 2], obs_time: f64) -> bool {
        if ch != 0 {
            return false;
        }
        self.prepare_clas_corrections(pos_llh, obs_time, 1, false)
    }

    /// fidelity: the rtkrcv post-start auxiliary grid-definition load. Upstream
    /// shares one grid table across the CLAS context; Rust stores a copy per
    /// channel because each channel owns its decoder state.
    pub fn set_clas_grid_def(&mut self, grid_pos: mrtk_clas::griddef::GridPos) {
        if let Some(channels) = self.clas.as_mut() {
            for ch in channels {
                ch.grid_pos = grid_pos.clone();
            }
        }
    }

    /// allocate the two upstream CLAS decode channels. The large atmospheric
    /// and bank rows are already heap vectors inside ChannelState, so this is
    /// safe before the configured server moves into its worker thread.
    pub fn init_clas(&mut self) {
        if self.clas.is_none() {
            self.clas = Some(vec![
                mrtk_clas::dispatch::ChannelState::default(),
                mrtk_clas::dispatch::ChannelState::default(),
            ]);
        }
    }

    /// allocate the upstream per-PRN MADOCA L6D decoder slots together with
    /// nav.pppiono. Rust infallible allocation collapses upstream's calloc
    /// failure fallback; both objects still appear or disappear together.
    pub fn init_madoca_iono(&mut self) {
        if self.mdciono.is_none() {
            self.mdciono = Some(
                std::iter::repeat_with(mrtk_rcv::miono::MdcL6d::default)
                    .take(mrtk_rcv::miono::MIONO_MAX_PRN)
                    .collect(),
            );
        }
        if self.nav.pppiono.is_none() {
            self.nav.pppiono = Some(mrtk_nav::pppiono::PppIono::default());
        }
    }

    /// fidelity: initialize the shared CLAS GPS week reference once from the
    /// rover clock. Later rover weeks never overwrite it; rollover increments
    /// live in per-subtype week_ref deltas.
    fn initialize_clas_week_ref(&mut self) {
        let now = self.rover_time();
        if now.sec <= 0 {
            return;
        }
        let week = now.gpst_week();
        if let Some(channels) = self.clas.as_mut() {
            if !mrtk_clas::dispatch::week_ref_isset(channels) {
                mrtk_clas::dispatch::set_week_ref(channels, week);
            }
        }
    }

    /// redirect one receiver-container CLAS L6 frame into the upstream PRN/pattern
    /// demux and feed all 250 bytes to the selected channel. Correction snapshots
    /// are applied in completion order after the channel borrow ends.
    fn redirect_clas_l6_frame(&mut self, frame: [u8; 250], tag: f64) {
        if self.clas.is_none() {
            return;
        }
        self.initialize_clas_week_ref();
        let (_ok, hdr) = mrtk_rcv::l6route::l6_parse_header(&frame);
        let now = self.rover_time();
        let routed = mrtk_clas::route::clas_route_l6frame(
            &mut self.clas_router,
            hdr.prn as i32,
            hdr.ptn,
            hdr.sf_ind,
            tag,
            self.prcopt.l6mrg,
            now,
        );
        if routed < 0 {
            return;
        }
        let ch_index = routed as usize;
        let sibling_anchor = {
            let channels = self.clas.as_ref().unwrap();
            mrtk_clas::dispatch::week_ref_anchor(&channels[1 - ch_index])
        };
        let mut snapshots = Vec::new();
        {
            let ch = &mut self.clas.as_mut().unwrap()[ch_index];
            mrtk_clas::dispatch::set_l6tag(ch, tag);
            let week = if now.sec > 0 {
                now.gpst_week()
            } else {
                ch.l6.week_base
            };
            for data in frame {
                let before = ch.nret10;
                mrtk_clas::dispatch::feed_byte_with_anchor(ch, data, week, sibling_anchor);
                if ch.nret10 == before {
                    continue;
                }
                let network = ch.grid.network;
                if network > 0 {
                    let fastfix = ch
                        .bank
                        .fastfix
                        .get(network as usize)
                        .copied()
                        .unwrap_or(false);
                    if let Some(corr) = mrtk_clas::corr::bank_get_close_realtime(
                        &ch.bank, ch.l6.time, network, fastfix,
                    ) {
                        ch.current = corr.clone();
                        mrtk_clas::dispatch::check_grid_status(ch, &corr);
                        snapshots.push(corr);
                    }
                } else if ch.bank.in_use {
                    for net in 1..mrtk_clas::griddef::CLAS_MAX_NETWORK as i32 {
                        let fastfix = ch.bank.fastfix.get(net as usize).copied().unwrap_or(false);
                        if let Some(corr) = mrtk_clas::corr::bank_get_close_realtime(
                            &ch.bank, ch.l6.time, net, fastfix,
                        ) {
                            mrtk_clas::dispatch::check_grid_status(ch, &corr);
                            snapshots.push(corr);
                        }
                    }
                }
            }
        }
        for corr in snapshots {
            self.update_clas_global(&corr, ch_index);
        }
    }

    /// Rust type adaptation between the byte-side MADOCA decoder region and
    /// the navigation-side correction store. Upstream shares one miono_region_t;
    /// this port's pre-existing rcv/nav split uses MAXSAT=231 integer-flag
    /// decoder tables and MAXSAT=255 boolean/integer-second nav tables, so the
    /// copy boundary converts representation without changing decoded values.
    fn miono_region_to_nav(src: &mrtk_rcv::miono::MionoRegion) -> mrtk_nav::pppiono::MionoRegion {
        let mut dst = mrtk_nav::pppiono::MionoRegion {
            rvalid: src.rvalid != 0,
            ralert: src.ralert != 0,
            narea: src.narea,
            ..Default::default()
        };
        for (src_area, dst_area) in src.area.iter().zip(dst.area.iter_mut()) {
            dst_area.avalid = src_area.avalid != 0;
            dst_area.sid = src_area.sid;
            dst_area.type_ = src_area.type_;
            dst_area.ref_ = src_area.ref_;
            dst_area.span = src_area.span;
            for (src_sat, dst_sat) in src_area.sat.iter().zip(dst_area.sat.iter_mut()) {
                dst_sat.t0_time = src_sat.t0.sec;
                dst_sat.sqi = src_sat.sqi;
                dst_sat.coef = src_sat.coef;
            }
        }
        dst
    }

    /// fidelity: rtksvrthread MADOCA ret16 service redirection. A whole
    /// receiver-container L6 frame is routed by its header PRN into the PRN's
    /// L6D decoder slot. The GPST week is anchored once from the freshest raw
    /// stream time; every one of the 250 container bytes is fed, and completed
    /// valid regions are copied into nav.pppiono before the decoder-side
    /// accumulation state is invalidated for the next coverage/correction set.
    fn redirect_madoca_l6_frame(&mut self, index: usize, frame: [u8; 250], tag: f64) {
        let Some(slot_count) = self.mdciono.as_ref().map(Vec::len) else {
            return;
        };
        let j = mrtk_rcv::miono::iono_slot_of(frame[4]);
        if j < 0 || j as usize >= slot_count {
            return;
        }
        let j = j as usize;
        if self.mdciono.as_ref().unwrap()[0].time.sec == 0 {
            let t = if self.raw[index].time.sec != 0 {
                self.raw[index].time
            } else {
                self.raw[0].time
            };
            if t.sec != 0 {
                for md in self.mdciono.as_mut().unwrap().iter_mut() {
                    mrtk_rcv::miono::init_miono(md, t);
                    md.time = t;
                    md.nbyte = 0;
                    md.re.rvalid = 0;
                    md.opt = self.prcopt.pppopt.clone();
                }
            }
        }
        if self.mdciono.as_ref().unwrap()[0].time.sec == 0 {
            return;
        }
        let md = &mut self.mdciono.as_mut().unwrap()[j];
        md.ftag = tag;
        for data in frame {
            if mrtk_rcv::miono::input_qzssl6d(md, data) != 10 || md.re.rvalid == 0 {
                continue;
            }
            let rid = md.rid;
            let region = Self::miono_region_to_nav(&md.re);
            if let Some(pppiono) = self.nav.pppiono.as_mut() {
                mrtk_nav::pppiono::pppiono_set_region(pppiono, rid, &region);
            }
            md.re.rvalid = 0;
            for area in md.re.area.iter_mut() {
                area.avalid = 0;
                for sat in area.sat.iter_mut() {
                    sat.t0.sec = 0;
                }
            }
        }
    }

    /// fidelity: the shared HAS/B2B service-copy gate. Upstream copies a
    /// completed HAS/B2B correction only when orbit and clock IODs agree and
    /// the correction epoch is not newer than the receiver message time; the
    /// input-side update flag is consumed by the copy.
    fn copy_service_ssr(
        nav_ssr: &mut [mrtk_nav::has::Ssr],
        service_ssr: &mut [mrtk_nav::has::Ssr],
        time: Gtime,
    ) {
        for i in 0..nav_ssr.len().min(service_ssr.len()) {
            if service_ssr[i].update == 0
                || service_ssr[i].iod[0] != service_ssr[i].iod[1]
                || time.timediff(&service_ssr[i].t0[0]) < -1e-3
            {
                continue;
            }
            nav_ssr[i] = service_ssr[i].clone();
            service_ssr[i].update = 0;
        }
    }

    /// fidelity: rtksvrthread PPP-B2b ret14 service redirection. The QGC
    /// receiver staging lane is the currently ported producer; upstream SBF
    /// BDSRawB2b staging remains a separate receiver-coverage lane.
    fn redirect_qgc_b2b(&mut self, index: usize) {
        if self.b2b.is_none() {
            return;
        }
        let prn = self.qgc[index].b2b_prn;
        let msg = self.qgc[index].b2b_msg;
        let time = self.qgc[index].b2b_time;
        let b2b = self.b2b.as_mut().unwrap();
        if mrtk_nav::b2b::b2b_input_msg(b2b, prn, &msg, time) == 10 {
            Self::copy_service_ssr(&mut self.nav_ssr_ch, &mut b2b.ssr, time);
        }
    }

    /// fidelity: rtksvrthread PPP-B2b ret14 redirection for receiver raw
    /// streams (SBF BDSRawB2b staging). On updated corrections (ret==10) the
    /// SSR channel copy uses the same IOD/time gating as the QGC path.
    fn redirect_sbf_b2b(&mut self, index: usize) {
        if self.b2b.is_none() {
            return;
        }
        let prn = self.raw[index].b2b_prn;
        let time = self.raw[index].b2b_time;
        let msg = self.raw[index].b2b_msg;
        let b2b = self.b2b.as_mut().unwrap();
        if mrtk_nav::b2b::b2b_input_msg(b2b, prn, &msg, time) == 10 {
            Self::copy_service_ssr(&mut self.nav_ssr_ch, &mut b2b.ssr, time);
        }
    }

    /// fidelity: rtksvrthread HAS ret13 redirection. A staged GALRAWCNAV page
    /// enters the Reed-Solomon page collection; a completed MT1 copies
    /// corrections into the SSR channel with the same gating as ret18.
    fn redirect_sbf_has(&mut self, index: usize) {
        if self.has.is_none() {
            return;
        }
        let prn = self.raw[index].has_prn;
        let time = self.raw[index].has_time;
        let page = self.raw[index].has_page;
        let has = self.has.as_mut().unwrap();
        if mrtk_nav::has::has_input_page(has, prn, &page, time) == 10 {
            Self::copy_service_ssr(&mut self.nav_ssr_ch, &mut has.ssr, time);
        }
    }

    /// fidelity: rtksvrthread receiver-recovered HAS ret18 redirection. A
    /// QGC-RAW-HASE6 frame already contains the Reed-Solomon recovered MT1
    /// bytes, so it bypasses page collection exactly as upstream does.
    fn redirect_qgc_has(&mut self, index: usize) {
        if self.has.is_none() {
            return;
        }
        let prn = self.qgc[index].has_prn;
        let time = self.qgc[index].has_time;
        let msg = mrtk_rcv::qgc::qgc_has_msg(&self.qgc[index]).map(|m| m.to_vec());
        let Some(msg) = msg else {
            return;
        };
        let has = self.has.as_mut().unwrap();
        if mrtk_nav::has::has_input_msg(has, prn, &msg, time) == 10 {
            Self::copy_service_ssr(&mut self.nav_ssr_ch, &mut has.ssr, time);
        }
    }

    /// fidelity: decoderaw observation/ephemeris/SSR lanes. Raw STRFMT_CLAS,
    /// receiver-container CLAS L6 redirection, MADOCA L6D ret16 redirection,
    /// MADOCA/raw-L6E SSR update and QGC HAS/B2B service redirection are wired.
    /// SBF HAS page/B2B staging remains a later receiver-coverage lane.
    pub fn decoderaw(&mut self, index: usize) -> usize {
        let mut fobs = 0usize;
        let nb = self.nb[index].max(0) as usize;
        self.initialize_mcssr_week_ref();
        let mut first_unconsumed = None;
        for i in 0..nb {
            let data = self.buff[index][i];
            let format = self.format[index];
            let ret = match format {
                STRFMT_RTCM2 => mrtk_rtcm::rtcm2::input_rtcm2(&mut self.rtcm[index], data),
                STRFMT_RTCM3 => mrtk_rtcm::rtcm::input_rtcm3(&mut self.rtcm[index], data),
                STRFMT_CLAS => {
                    self.init_clas();
                    /* fidelity: inpstr2(index1)->ch1, inpstr3(index2)->ch0 */
                    let ch_index = if index == 1 { 1 } else { 0 };
                    let obst = self.rover_time();
                    let obs_unix = obst.sec as f64 + obst.frac;
                    let l6time = self.clas.as_ref().unwrap()[ch_index].l6.time;
                    /* fidelity: stop consuming L6 when it runs more than
                    60 s ahead of rover time, preserving the unprocessed
                    tail for a later server cycle. Upstream performs this
                    gate before the once-only week-reference initialization. */
                    if l6time > 0.0 && obst.sec > 0 && l6time - obs_unix > 60.0 {
                        first_unconsumed = Some(i);
                        break;
                    }
                    self.initialize_clas_week_ref();
                    let sibling_anchor = {
                        let channels = self.clas.as_ref().unwrap();
                        mrtk_clas::dispatch::week_ref_anchor(&channels[1 - ch_index])
                    };
                    let week = if obst.sec > 0 {
                        obst.gpst_week()
                    } else {
                        self.clas.as_ref().unwrap()[ch_index].l6.week_base
                    };
                    let ch = &mut self.clas.as_mut().unwrap()[ch_index];
                    let service_before = ch.nret10;
                    mrtk_clas::dispatch::feed_byte_with_anchor(ch, data, week, sibling_anchor);
                    let completed = ch.nret10 > service_before;
                    let mut snapshots = Vec::new();
                    if completed {
                        /* fidelity: once grid resolution selects a network,
                        correction arrival refreshes only that network; before
                        selection upstream scans every network as bootstrap */
                        let network = ch.grid.network;
                        if network > 0 {
                            let fastfix = ch
                                .bank
                                .fastfix
                                .get(network as usize)
                                .copied()
                                .unwrap_or(false);
                            if let Some(corr) = mrtk_clas::corr::bank_get_close_realtime(
                                &ch.bank, ch.l6.time, network, fastfix,
                            ) {
                                ch.current = corr.clone();
                                mrtk_clas::dispatch::check_grid_status(ch, &corr);
                                snapshots.push(corr);
                            }
                        } else if ch.bank.in_use {
                            for net in 1..mrtk_clas::griddef::CLAS_MAX_NETWORK as i32 {
                                let fastfix =
                                    ch.bank.fastfix.get(net as usize).copied().unwrap_or(false);
                                if let Some(corr) = mrtk_clas::corr::bank_get_close_realtime(
                                    &ch.bank, ch.l6.time, net, fastfix,
                                ) {
                                    mrtk_clas::dispatch::check_grid_status(ch, &corr);
                                    snapshots.push(corr);
                                }
                            }
                        }
                    }
                    for corr in &snapshots {
                        self.update_clas_global(corr, ch_index);
                    }
                    if completed {
                        /* upstream decode_qzs_msg returns 10 whenever a
                        sync=0 correction message closes an epoch piece */
                        10
                    } else {
                        0
                    }
                }
                STRFMT_UBX => {
                    let ret = mrtk_rcv::ubx::input_ubx(&mut self.ubx[index], data);
                    /* fidelity: input_ubx writes the receiver raw lane; mirror
                    observation epochs into rtksvr exactly as other raw formats */
                    match ret {
                        1 => {
                            self.raw[index].obs = self.ubx[index].raw.obs.clone();
                            self.raw[index].time = self.ubx[index].raw.time;
                        }
                        2 => {
                            let sat = self.ubx[index].raw.ephsat;
                            let set = self.ubx[index].raw.ephset.max(0) as usize;
                            self.raw[index].ephsat = sat;
                            self.raw[index].ephset = set as i32;
                            let idx = (sat - 1).max(0) as usize + MAXSAT * set;
                            if let (Some(&src), Some(dst)) = (
                                self.ubx[index].raw.nav_eph.get(idx),
                                self.raw[index].nav_eph.get_mut(idx),
                            ) {
                                *dst = src;
                            }
                        }
                        3 => {
                            self.raw[index].sbs_week = self.ubx[index].raw.sbs_week;
                            self.raw[index].sbs_tow = self.ubx[index].raw.sbs_tow;
                            self.raw[index].sbs_prn = self.ubx[index].raw.sbs_prn;
                            self.raw[index].sbs_band = self.ubx[index].raw.sbs_band;
                            self.raw[index].sbs_msg = self.ubx[index].raw.sbs_msg;
                        }
                        9 => {
                            self.raw[index].ion_gps = self.ubx[index].raw.ion_gps;
                            self.raw[index].ion_gal = self.ubx[index].raw.ion_gal;
                            self.raw[index].ion_qzs = self.ubx[index].raw.ion_qzs;
                            self.raw[index].ion_cmp = self.ubx[index].raw.ion_cmp;
                            self.raw[index].ion_irn = self.ubx[index].raw.ion_irn;
                            self.raw[index].utc_gps = self.ubx[index].raw.utc_gps;
                            self.raw[index].utc_glo = self.ubx[index].raw.utc_glo;
                            self.raw[index].utc_gal = self.ubx[index].raw.utc_gal;
                            self.raw[index].utc_qzs = self.ubx[index].raw.utc_qzs;
                            self.raw[index].utc_cmp = self.ubx[index].raw.utc_cmp;
                            self.raw[index].utc_irn = self.ubx[index].raw.utc_irn;
                            self.raw[index].utc_sbs = self.ubx[index].raw.utc_sbs;
                        }
                        _ => {}
                    }
                    if ret == 10 || ret == 16 {
                        self.raw[index].l6tag = self.ubx[index].raw.l6tag;
                        self.raw[index].l6frame = self.ubx[index].raw.l6frame;
                    }
                    ret
                }
                STRFMT_DGS => {
                    let ret = self.dgs[index].input(data, None);
                    if ret == 10 || ret == 16 {
                        self.raw[index].l6tag = self.dgs[index].l6tag;
                        self.raw[index].l6frame = self.dgs[index].l6frame;
                        self.raw[index].ephsat = self.dgs[index].ephsat;
                    }
                    ret
                }
                STRFMT_QGC => {
                    let ret = mrtk_rcv::qgc::input_qgc(&mut self.qgc[index], data);
                    /* fidelity: rtcm_to_raw — the embedded RTCM3 decoder is the
                    decode-side store, while decoderaw/update_svr consume the
                    receiver-raw lane. Mirror the completed observation,
                    ephemeris and clock exactly as upstream input_qgc does. */
                    match ret {
                        1 => {
                            self.raw[index].obs = self.qgc[index].rtcm.obs.clone();
                            self.raw[index].time = self.qgc[index].rtcm.time;
                        }
                        2 => {
                            let sat = self.qgc[index].rtcm.ephsat;
                            let set = self.qgc[index].rtcm.ephset;
                            self.raw[index].ephsat = sat;
                            self.raw[index].ephset = set;
                            let (sys, prn) = satsys(sat);
                            if sys == NavSys::Glo {
                                let idx = (prn - 1).max(0) as usize;
                                if let (Some(&src), Some(dst)) = (
                                    self.qgc[index].rtcm.nav_geph.get(idx),
                                    self.raw[index].nav_geph.get_mut(idx),
                                ) {
                                    *dst = src;
                                }
                            } else if sat > 0 {
                                let src_idx = (sat - 1) as usize + MAXSAT * set.max(0) as usize;
                                let dst_idx = src_idx;
                                if let (Some(&src), Some(dst)) = (
                                    self.qgc[index].rtcm.nav_eph.get(src_idx),
                                    self.raw[index].nav_eph.get_mut(dst_idx),
                                ) {
                                    *dst = src;
                                }
                            }
                        }
                        _ => {}
                    }
                    if ret == 10 || ret == 16 {
                        self.raw[index].l6tag = self.qgc[index].l6tag;
                        self.raw[index].l6frame = self.qgc[index].l6frame;
                        self.raw[index].ephsat = self.qgc[index].ephsat;
                    }
                    ret
                }
                STRFMT_L6E => mrtk_rcv::mcssr::input_qzssl6e(&mut self.l6e[index], data),
                STRFMT_OEM4 | STRFMT_OEM3 | STRFMT_SS2 | STRFMT_CRES | STRFMT_JAVAD
                | STRFMT_BINEX | STRFMT_SEPT => {
                    mrtk_rcv::input_raw(&mut self.raw[index], format, data)
                }
                _ => 0,
            };

            let container_frame = (ret == 10 || ret == 16) && l6_container(format);
            if !container_frame {
                match ret {
                    1 => {
                        let obs = if matches!(format, STRFMT_RTCM2 | STRFMT_RTCM3) {
                            self.rtcm[index].obs.clone()
                        } else {
                            self.raw[index].obs.clone()
                        };
                        self.update_obs(&obs, index, fobs);
                        if fobs < MAXOBSBUF {
                            fobs += 1;
                        } else {
                            self.prcout += 1;
                        }
                    }
                    2 => {
                        let (ephsat, ephset) = if matches!(format, STRFMT_RTCM2 | STRFMT_RTCM3) {
                            (self.rtcm[index].ephsat, self.rtcm[index].ephset as usize)
                        } else {
                            (self.raw[index].ephsat, self.raw[index].ephset as usize)
                        };
                        self.update_eph(ephsat, ephset, index);
                    }
                    3 => {
                        /* fidelity: update_sbs — an L5 DFMC frame feeds the
                        SouthPAN PVS fast corrections directly into the shared
                        correction table when that service owns it */
                        if self.prcopt.correction == 7
                            && self.raw[index].sbs_band == mrtk_nav::sbas::SBS_BAND_L5 as i32
                        {
                            let msg = mrtk_nav::sbas::SbsMsg {
                                week: self.raw[index].sbs_week,
                                tow: self.raw[index].sbs_tow,
                                prn: self.raw[index].sbs_prn,
                                band: self.raw[index].sbs_band as u8,
                                msg: self.raw[index].sbs_msg,
                            };
                            mrtk_nav::sbas::sbsupdatepvs(&msg, &mut self.nav_ssr_ch);
                        }
                        self.nmsg[index][3] += 1;
                    }
                    9 => {
                        /* fidelity: update_ionutc — receiver-decoded ionosphere/UTC
                        parameter tables transfer only from the selected nav input */
                        if self.navsel == 0 || self.navsel == index as i32 + 1 {
                            let raw = &self.raw[index];
                            self.nav.ion_gps = raw.ion_gps;
                            self.nav.ion_gal = raw.ion_gal;
                            self.nav.ion_qzs = raw.ion_qzs;
                            self.nav.ion_cmp = raw.ion_cmp;
                            self.nav.ion_irn = raw.ion_irn;
                            self.nav.utc_gps = raw.utc_gps;
                            self.nav.utc_glo = raw.utc_glo;
                            self.nav.utc_gal = raw.utc_gal;
                            self.nav.utc_qzs = raw.utc_qzs;
                            self.nav.utc_cmp = raw.utc_cmp;
                            self.nav.utc_irn = raw.utc_irn;
                            self.nav.utc_sbs = raw.utc_sbs;
                        }
                        self.nmsg[index][2] += 1;
                    }
                    7 => self.nmsg[index][5] += 1,
                    10 | 15 => {
                        if self.rtksvr_ssr_applicable(index, ret) {
                            self.update_ssr(index);
                        }
                    }
                    17 => self.nmsg[index][8] += 1,
                    -1 => self.nmsg[index][9] += 1,
                    _ => {}
                }
            }
            if ret == 10 && l6_container(format) {
                let frame = self.raw[index].l6frame;
                let tag = self.raw[index].l6tag;
                self.redirect_clas_l6_frame(frame, tag);
            }
            if ret == 16 && l6_container(format) {
                let frame = self.raw[index].l6frame;
                let tag = self.raw[index].l6tag;
                self.redirect_madoca_l6_frame(index, frame, tag);
            }
            if ret == 14 && format == STRFMT_QGC {
                self.redirect_qgc_b2b(index);
            }
            if ret == 14 && format != STRFMT_QGC {
                self.redirect_sbf_b2b(index);
            }
            if ret == 13 {
                self.redirect_sbf_has(index);
            }
            if ret == 18 && format == STRFMT_QGC {
                self.redirect_qgc_has(index);
            }
        }
        let consumed = first_unconsumed.unwrap_or(nb);
        if consumed < nb {
            // fidelity: upstream decoderaw memmoves the rate-limited tail but
            // then unconditionally clears nb[index] at function exit. The
            // apparent preservation is therefore dead code in the C baseline:
            // the bytes are dropped. This lossy scheduling is observable in the
            // correction bank — it slows ring turnover enough that the sparse
            // network-7 phase-bias base survives for the next 30 s orbit slot.
        }
        self.nb[index] = 0;
        fobs
    }

    /// fidelity: rover_time — RTCM rover time comes from rtcm[0], receiver-raw
    /// rover time from raw[0]
    pub fn rover_time(&self) -> Gtime {
        if matches!(self.format[0], STRFMT_RTCM2 | STRFMT_RTCM3) {
            self.rtcm[0].time
        } else {
            self.raw[0].time
        }
    }

    /// fidelity: rtksvrstart initial raw/rtcm time seeding for one input stream
    pub fn seed_input_time(&mut self, index: usize) {
        let time = strgettime(&self.stream[index]);
        self.raw[index].time = time;
        self.rtcm[index].time = time;
    }
}
