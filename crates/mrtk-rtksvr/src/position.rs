//! fidelity: the rover-epoch positioning/output lane of rtksvrthread.
//! The first engine lane is upstream PMODE_SINGLE: rtkpos computes the rover
//! SPP solution and returns immediately. Rust structural adaptation: because
//! the existing postprocessing Rtk engine object does not own an upstream-style
//! solution record, rtksvr owns `sol` and the SPP warm-start state directly.

use crate::svr::{RtkSvr, MAXSOLBUF};
use mrtk_core::coord::{ecef2pos, CLIGHT};
use mrtk_core::time::timeset;
use mrtk_io::sig::satno2sysprn;
use mrtk_io::sigplan::code2freq;
use mrtk_nav::satpos::NavSys;
use mrtk_opt::types::PrcOpt;
use mrtk_post::sol::{outsolexs, outsolheads, outsols, NmeaSsat, Sol};
use mrtk_rtcm::msm::{Obs, Obsd, SNR_UNIT};
use mrtk_spp::spp::{
    pntpos_ext, pntpos_with_init, pntpos_with_init_tdcp, SatData, SppObs, SppOptions,
    SppPrevSolution, SppSolution, NX,
};
use mrtk_stream::stream::{strwrite, tickget};

pub const SOLQ_NONE: i32 = 0;
pub const SOLQ_SINGLE: i32 = 5;
pub const SOLQ_PPP: i32 = 6;
pub const PMODE_SINGLE: i32 = 0;
pub const PMODE_PPP_KINEMA: i32 = 6;
pub const PMODE_PPP_STATIC: i32 = 7;
pub const PMODE_PPP_FIXED: i32 = 8;
pub const PMODE_PPP_RTK: i32 = 9;
pub const PMODE_VRS_RTK: i32 = 12;
const PMODE_FIXED: i32 = 5;
const IONOOPT_BRDC: i32 = 1;
const IONOOPT_IFLC: i32 = 3;
const TROPOPT_SAAS: i32 = 1;
const DTTOL: f64 = 0.025;
const MAXOBS_POS: usize = 96;

/// fidelity: the ssat handoff at the end of pntpos. Azimuth/elevation rows
/// are copied for every input observation, while `vs` is set only for rows
/// accepted by estpos/RAIM; all other satellites restart invalid each epoch.
/// fidelity: iflc_freq2_idx for the realtime rover seed. CLAS reserves slot 2
/// for Galileo/SBAS; IGS products scan the upstream primary-slot width
/// (NFREQ=5 in the b9bf build) when conventional slot 1 is absent.
fn realtime_spp_second_slot(
    d: &Obsd,
    sys: NavSys,
    sysbit: i32,
    use_iflc: bool,
    correction: i32,
    nav: &mrtk_nav::eph::Nav,
) -> usize {
    if !use_iflc {
        return 1;
    }
    if correction == 6 && matches!(sys, NavSys::Gal | NavSys::Sbs) {
        return 2;
    }
    if correction == 1 && d.p.get(1).copied().unwrap_or(0.0) == 0.0 {
        for j in 2..mrtk_rtcm::msm::NFREQ {
            if d.p[j] == 0.0 || d.code[j] == 0 {
                continue;
            }
            let fcn = if sys == NavSys::Glo {
                let Some(geph) = nav.geph_for(d.sat, d.time) else {
                    continue;
                };
                geph.frq
            } else {
                0
            };
            if code2freq(sysbit as u32, d.code[j], fcn, None) != 0.0 {
                return j;
            }
        }
    }
    1
}

fn propagate_spp_ssat(ppp: &mut mrtk_ppp::ppp::Ppp, spobs: &[SppObs], solution: &SppSolution) {
    for ssat in &mut ppp.ssat {
        ssat.azel = [0.0; 2];
        ssat.azel_el = 0.0;
        ssat.vs = false;
    }
    for (row, o) in spobs.iter().enumerate() {
        if !(1..=mrtk_ppp::ppp::MAXSAT as i32).contains(&o.sat) {
            continue;
        }
        let ssat = &mut ppp.ssat[(o.sat - 1) as usize];
        if let Some(azel) = solution.azels.get(row) {
            ssat.azel = *azel;
            ssat.azel_el = azel[1];
        }
        ssat.vs = solution.vsat.get(row).copied().unwrap_or(false);
    }
}

fn propagate_spp_ssat_ppprtk(
    eng: &mut mrtk_ppprtk::engine::PppRtkEngine,
    spobs: &[SppObs],
    solution: &SppSolution,
) {
    for ssat in &mut eng.ssat {
        ssat.vs = false;
        ssat.az = 0.0;
        ssat.el = 0.0;
    }
    for (row, o) in spobs.iter().enumerate() {
        if !(1..=mrtk_ppprtk::state::MAXSAT as i32).contains(&o.sat) {
            continue;
        }
        let ssat = &mut eng.ssat[(o.sat - 1) as usize];
        if let Some(azel) = solution.azels.get(row) {
            ssat.az = azel[0];
            ssat.el = azel[1];
        }
        ssat.vs = solution.vsat.get(row).copied().unwrap_or(false);
    }
}

fn update_ppprtk_fix_slip_epilogue(
    eng: &mut mrtk_ppprtk::engine::PppRtkEngine,
    stat: i32,
    nf: usize,
) {
    /* fidelity: ppp_rtk_pos epilogue degrades held fix candidates unless the
    epoch itself is FIX, and latches bit1 epoch slips into cumulative slipc. */
    for ssat in &mut eng.ssat {
        for f in 0..nf.min(ssat.fix.len()) {
            if ssat.fix[f] == 2 && stat != mrtk_ppprtk::engine::SOLQ_FIX {
                ssat.fix[f] = 1;
            }
            if ssat.slip.get(f).copied().unwrap_or(0) & 1 != 0 && f < ssat.slipc.len() {
                ssat.slipc[f] = 1;
            }
        }
    }
}

fn save_ppprtk_snr_epilogue(eng: &mut mrtk_ppprtk::engine::PppRtkEngine, obs: &Obs, nf: usize) {
    /* fidelity: ppp_rtk_pos epilogue saves the raw rover SNR into shared ssat
    for every input row/frequency, independent of residual acceptance. Rust's
    receiver decoders already store observations in semantic sigplan slots. */
    for d in obs.data.iter().take(obs.n).filter(|d| d.rcv == 1) {
        if !(1..=mrtk_ppprtk::state::MAXSAT as i32).contains(&d.sat) {
            continue;
        }
        let ssat = &mut eng.ssat[(d.sat - 1) as usize];
        for f in 0..nf.min(ssat.snr.len()).min(d.snr.len()) {
            ssat.snr[f] = d.snr[f];
        }
    }
}

fn save_ppprtk_output_epilogue_if_reached(
    eng: &mut mrtk_ppprtk::engine::PppRtkEngine,
    obs: &Obs,
    nf: usize,
) {
    if !eng.sol_position_written() {
        return;
    }
    save_ppprtk_snr_epilogue(eng, obs, nf);
    let stat = eng.sol.stat;
    update_ppprtk_fix_slip_epilogue(eng, stat, nf);
}

fn seed_uses_iflc(prcopt: &PrcOpt) -> bool {
    if prcopt.mode == PMODE_SINGLE {
        prcopt.ionoopt == IONOOPT_IFLC
    } else {
        prcopt.nf > 1 && prcopt.mode > PMODE_FIXED
    }
}

/// fidelity: rtkpos SPP-option setup. PPP-RTK/VRS force the broadcast
/// ephemeris seed lane and SEEDENH_BASE overlays the upstream Sigma-epsilon
/// C/N0 weighting parameters.
fn spp_solver_options(prcopt: &PrcOpt) -> SppOptions {
    // fidelity: pntpos precise-mode override — PPP/PPP-RTK/VRS seeds ignore
    // the engine ionosphere/tropopause options and use IFLC (nf>1) or broadcast
    // ionosphere plus Saastamoinen tropopause.
    let precise_seed = prcopt.mode != PMODE_SINGLE;
    let seed_iflc = seed_uses_iflc(prcopt);
    let mut opt = SppOptions {
        elmin: prcopt.elmin,
        iono_brdc: if precise_seed {
            !seed_iflc
        } else {
            prcopt.ionoopt == IONOOPT_BRDC
        },
        trop_saas: if precise_seed {
            true
        } else {
            prcopt.tropopt == TROPOPT_SAAS
        },
        use_iflc: if precise_seed {
            seed_iflc
        } else {
            prcopt.ionoopt == IONOOPT_IFLC
        },
        iono_off_error: prcopt.ionoopt == 0,
        trop_off_error: prcopt.tropopt == 0,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [prcopt.snrmask.ena[0] != 0, prcopt.snrmask.ena[1] != 0],
            mask: prcopt.snrmask.mask,
        },
        /* upstream pntpos iterates to its fixed MAXITR=10; prcopt.niter is
        the relative-positioning iteration count, not the SPP solver cap */
        ..Default::default()
    };
    opt.err.copy_from_slice(&prcopt.err);
    let qzs_fnum =
        mrtk_io::sigplan::freq_idx2freq_num(mrtk_io::sigplan::SYS_QZS, 1, Some(&prcopt.sigplan));
    if qzs_fnum > 0 {
        opt.freq2_qzs = mrtk_io::sigplan::freq_num2freq(
            mrtk_io::sigplan::SYS_QZS,
            qzs_fnum,
            0,
            Some(&prcopt.sigplan),
        );
    }
    opt.rejethres = prcopt.rejethres;
    opt.rejeminsat = prcopt.rejeminsat.max(0) as usize;
    opt.raim_fde = prcopt.posopt[4] != 0;
    opt.maxgdop = prcopt.maxgdop;
    opt.ign_chierr = prcopt.ign_chierr != 0;
    opt.robust = prcopt.robust;
    opt.robustk = prcopt.robustk;
    if prcopt.mode == PMODE_PPP_RTK || prcopt.mode == PMODE_VRS_RTK {
        if opt.rejethres == 0.0 {
            opt.rejethres = 20.0;
        }
        if opt.rejeminsat == 0 {
            opt.rejeminsat = 7;
        }
        if prcopt.enhanced_spp_seed >= 1 {
            opt.err[5] = 50.0;
            opt.err[6] = 0.5;
            opt.tdcp = true;
            opt.tdcpjump = 5.0;
            opt.thresdop = 1.0;
            if prcopt.enhanced_spp_seed == 2 {
                opt.robust = 1;
                opt.robustk = [1.5, 4.0];
            }
        }
    }
    opt
}

/// fidelity: upstream PPP-RTK writes only rr[0..3] from xa/x into sol->rr.
/// rr[3..6] keeps the SPP/TDCP velocity used by outnmea_rmc.
fn ppprtk_solution_rr_with_position(seed_rr: [f64; 6], pos: &[f64]) -> [f64; 6] {
    let mut rr = seed_rr;
    rr[..3].copy_from_slice(&pos[..3]);
    rr
}

/// fidelity: upstream overwrites rtk->sol.ns only in the measurement-update
/// epilogue. A lack-of-valid-satellites rejection exposes that reduced count,
/// while earlier zdres/filter failures leave the SPP seed count untouched.
fn ppprtk_failed_solution_ns(seed_ns: i32, measurement_ns: Option<usize>) -> i32 {
    measurement_ns.map_or(seed_ns, |ns| ns as i32)
}

/// fidelity: upstream PPP-RTK epilogue correction age — the freshest SSR clock
/// timestamp over every observation and every active correction channel.
fn ppprtk_correction_age(obs: &Obs, nav_ssr_ch: &[mrtk_nav::has::Ssr], nch: usize) -> f64 {
    let mut age = 1e4f64;
    for ch in 0..nch {
        for d in obs.data.iter().take(obs.n.min(MAXOBS_POS)) {
            if !(1..=crate::svr::MAXSAT as i32).contains(&d.sat) {
                continue;
            }
            let si = (d.sat - 1) as usize;
            let idx = ch * crate::svr::MAXSAT + si;
            if let Some(ssr) = nav_ssr_ch.get(idx) {
                let sat_age = d.time.timediff(&ssr.t0[1]) as f32 as f64;
                if age > sat_age {
                    age = sat_age;
                }
            }
        }
    }
    age
}

/// fidelity: the PPP-RTK solution-write epilogue exposes the pre-reset float
/// position/covariance even when residual formation produced no measurements;
/// only the public status falls back to single.
fn write_failed_meas_solution(sol: &mut Sol, engine: &mrtk_ppprtk::engine::PppRtkEngine) {
    sol.rr = ppprtk_solution_rr_with_position(sol.rr, &engine.x);
    let nx = engine.layout.nx();
    if nx >= 3 && engine.p.len() >= nx * nx {
        sol.qr = [
            engine.p[0],
            engine.p[1 + nx],
            engine.p[2 + 2 * nx],
            engine.p[nx],
            engine.p[1 + 2 * nx],
            engine.p[2 * nx],
        ];
    }
}

fn reset_failed_meas_states(
    engine: &mut mrtk_ppprtk::engine::PppRtkEngine,
    dynamics: bool,
    bridged: bool,
) {
    if bridged {
        return;
    }
    if dynamics {
        engine.x.fill(0.0);
    } else {
        for v in engine.x.iter_mut().skip(3) {
            *v = 0.0;
        }
    }
    engine.tupd_gps_s = 0.0;
}

/// fidelity: upstream restore_outc — a short correction outage is not a
/// carrier outage. When the gap bridge applies, undo the unconditional
/// udbias outage increment for carriers present in the raw rover epoch.
fn restore_outc_gap(
    engine: &mut mrtk_ppprtk::engine::PppRtkEngine,
    meas_obs: &[mrtk_ppprtk::meas::MeasObs],
    outc0: &[Vec<u32>],
    nf: usize,
) {
    for o in meas_obs {
        let si = (o.sat - 1) as usize;
        if si >= engine.ssat.len() || si >= outc0.len() {
            continue;
        }
        for f in 0..nf {
            if o.l.get(f).copied().unwrap_or(0.0) != 0.0
                && f < engine.ssat[si].outc.len()
                && f < outc0[si].len()
            {
                engine.ssat[si].outc[f] = outc0[si][f];
            }
        }
    }
}

impl RtkSvr {
    /// Convert one merged realtime epoch into the rover-only SPP observation
    /// shape. Carrier slots in receiver decoders follow the same NFREQ-first
    /// slot convention as postprocessing; extended slots are not primary
    /// frequencies and therefore are not consumed by this minimal lane.
    fn rover_spp_obs(&self, obs: &Obs) -> Vec<SppObs> {
        obs.data
            .iter()
            .take(obs.n)
            .filter(|d| d.rcv == 1 && d.p[0] != 0.0)
            .filter_map(|d| {
                let (sys, _) = satno2sysprn(d.sat)?;
                if matches!(sys, NavSys::Sbs | NavSys::Irn) {
                    return None;
                }
                let sysbit = match sys {
                    NavSys::Gps => 0x01,
                    NavSys::Sbs => 0x02,
                    NavSys::Glo => 0x04,
                    NavSys::Gal => 0x08,
                    NavSys::Qzs => 0x10,
                    NavSys::Cmp => 0x20,
                    NavSys::Irn => 0x40,
                };
                if self.prcopt.navsys & sysbit == 0 {
                    return None;
                }
                let second = realtime_spp_second_slot(
                    d,
                    sys,
                    sysbit,
                    seed_uses_iflc(&self.prcopt),
                    self.prcopt.correction,
                    &self.nav,
                );
                Some(SppObs {
                    time: d.time,
                    sat: d.sat,
                    sys,
                    p: d.p[0],
                    snr: d.snr[0] as f64 * SNR_UNIT,
                    snr2: d.snr[second] as f64 * SNR_UNIT,
                    freq2_idx: second,
                    code: d.code[0],
                    code2: d.code[second],
                    // Physical secondary pseudorange; measurement consumption is
                    // solver-mode gated, while satposs may use it for geometry.
                    p2: d.p[second],
                    l: d.l[0],
                    d: d.d[0],
                    lli: d.lli[0],
                })
            })
            .collect()
    }

    /// fidelity: the PMODE_SINGLE branch of rtkpos — rover SPP first, then an
    /// immediate return. The solver state is warm-started across epochs exactly
    /// as the continuous upstream rtk control object does.
    pub fn rtkpos_single(&mut self, obs: &Obs) -> bool {
        if self.prcopt.mode != PMODE_SINGLE {
            return false;
        }
        self.spp_seed(obs)
    }

    /// rover SPP seed shared by upstream rtkpos. PMODE_SINGLE returns here;
    /// PPP-RTK uses the same solution as the filter cold-start seed and grid
    /// anchor before entering the PPP-RTK measurement chain.
    fn spp_seed(&mut self, obs: &Obs) -> bool {
        let spobs = self.rover_spp_obs(obs);
        if spobs.is_empty() {
            self.sol = Sol::default();
            return false;
        }
        let opt = spp_solver_options(&self.prcopt);
        let ion = self.nav.ion_gps;
        // fidelity: estpos warm-starts only xyz from the previous solution;
        // receiver clock and inter-system offset states restart at zero each epoch
        self.spp_x[..3].copy_from_slice(&self.sol.rr[..3]);
        self.spp_x[3..].fill(0.0);
        let prev = SppPrevSolution {
            time: self.sol.time,
            rr: [self.sol.rr[0], self.sol.rr[1], self.sol.rr[2]],
            valid: self.sol.time.sec != 0
                && (self.sol.rr[0] * self.sol.rr[0]
                    + self.sol.rr[1] * self.sol.rr[1]
                    + self.sol.rr[2] * self.sol.rr[2])
                    .sqrt()
                    > 0.0,
        };
        // fidelity: rtkpos copies rtk->opt into the private SPP options. Only
        // PPP-RTK/VRS override that copy to broadcast; PPP keeps sateph=SSRAPC/
        // SSRCOM, so the seed's satposs lane must consume the realtime SSR table
        // rather than silently falling back to broadcast ephemeris.
        let force_brdc = matches!(self.prcopt.mode, PMODE_PPP_RTK | PMODE_VRS_RTK);
        let use_ssr = !force_brdc && matches!(self.prcopt.sateph, 3 | 4);
        let ssr_sd = if use_ssr {
            let reference = if self.prcopt.sateph == 4 {
                mrtk_models::ssrpos::SsrReference::Com
            } else {
                mrtk_models::ssrpos::SsrReference::Apc
            };
            let teph = spobs[0].time;
            Some(
                spobs
                    .iter()
                    .map(|o| {
                        let mut row = SatData {
                            rs: [0.0; 3],
                            rsv: [0.0; 3],
                            dts: 0.0,
                            ddts: 0.0,
                            var: 0.0,
                            ok: false,
                        };
                        let idx = (o.sat - 1).max(0) as usize;
                        let Some(ssr) = self.nav_ssr_ch.get(idx) else {
                            return row;
                        };
                        let pos = mrtk_models::ssrpos::satposs_ssr(
                            teph,
                            o.time,
                            o.sat,
                            &[o.p, o.p2],
                            &self.nav,
                            ssr,
                            reference,
                            None,
                            Some(&self.prcopt.sigplan),
                        );
                        if pos.ok {
                            row.rs = [pos.rs[0], pos.rs[1], pos.rs[2]];
                            row.rsv = [pos.rs[3], pos.rs[4], pos.rs[5]];
                            row.dts = pos.dts[0];
                            row.ddts = pos.dts[1];
                            row.var = pos.var;
                            row.ok = true;
                        }
                        row
                    })
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        };
        let solution = if let Some(sd) = ssr_sd.as_ref() {
            pntpos_ext(&spobs, sd, &self.nav, &opt, &ion, &mut self.spp_x)
        } else if opt.tdcp {
            pntpos_with_init_tdcp(
                &spobs,
                &self.nav,
                &opt,
                &ion,
                &mut self.spp_x,
                &mut self.spp_tdcp,
                &prev,
            )
        } else {
            pntpos_with_init(&spobs, &self.nav, &opt, &ion, &mut self.spp_x)
        };
        let Some(solution) = solution else {
            // fidelity: pntpos overwrites time/status even when estimation fails,
            // but leaves the previous position state available to the next epoch
            self.sol.time = obs.data[0].time;
            self.sol.stat = SOLQ_NONE;
            return false;
        };
        // fidelity: upstream pntpos writes the freshly estimated state before
        // later validation/jump rejection can clear only the solution status.
        self.spp_dtr = solution.xclk;
        // fidelity: upstream estpos clears and rewrites rtk->ssat azel for
        // every input observation before the positioning engine continues.
        // PPP temporal updates (notably ionospheric process noise) consume
        // this current-epoch SPP geometry rather than stale PPP residuals.
        if matches!(
            self.prcopt.mode,
            PMODE_PPP_KINEMA | PMODE_PPP_STATIC | PMODE_PPP_FIXED
        ) {
            if let Some(ppp) = self.ppp_engine.as_mut() {
                propagate_spp_ssat(ppp, &spobs, &solution);
            }
        }
        if self.prcopt.mode == PMODE_PPP_RTK {
            if let Some(engine) = self.ppprtk_engine.as_mut() {
                propagate_spp_ssat_ppprtk(engine, &spobs, &solution);
            }
        }
        self.sol = Sol {
            // fidelity: SppSolution::time is already the upstream
            // receiver-clock-corrected estpos solution time.
            time: solution.time,
            rr: [
                solution.rr[0],
                solution.rr[1],
                solution.rr[2],
                solution.vel[0],
                solution.vel[1],
                solution.vel[2],
            ],
            qr: solution.qr,
            qv: solution.qv,
            stat: if solution.rejected {
                SOLQ_NONE
            } else {
                SOLQ_SINGLE
            },
            ns: solution.ns as i32,
            age: 0.0,
            ratio: 0.0,
            refid: 0,
        };
        !solution.rejected
    }

    /// convert rover rows of the merged realtime epoch into the assembler's
    /// observation shape. Receiver-native decoders already store upstream
    /// OBSCODES indices in the configured semantic signal-plan slots.
    fn rover_meas_obs(&self, obs: &Obs) -> Vec<mrtk_ppprtk::meas::MeasObs> {
        obs.data
            .iter()
            .take(obs.n)
            .filter(|d| d.rcv == 1)
            .map(|d| mrtk_ppprtk::meas::MeasObs {
                time: d.time,
                sat: d.sat,
                code: d.code,
                l: d.l,
                p: d.p,
                snr: std::array::from_fn(|i| d.snr[i] as f64 * SNR_UNIT),
                lli: d.lli,
            })
            .collect()
    }

    /// fidelity: the PMODE_PPP_* branch of rtkpos. The rover SPP seed is
    /// computed first. It remains the fallback state when the persistent PPP
    /// filter has no valid update, subject to upstream out-outsingle suppression,
    /// matching upstream's unconditional rtkpos return after pppos. The minimal
    /// shell is the broadcast+SSR APC/COM lane.
    pub fn rtkpos_ppp(&mut self, obs: &Obs) -> bool {
        if !matches!(
            self.prcopt.mode,
            PMODE_PPP_KINEMA | PMODE_PPP_STATIC | PMODE_PPP_FIXED
        ) {
            return false;
        }
        if obs.n == 0 {
            self.sol.stat = SOLQ_NONE;
            return false;
        }
        let sppok = self.spp_seed(obs);
        if !sppok && self.prcopt.dynamics == 0 {
            self.sol.stat = SOLQ_NONE;
            return false;
        }
        /* fidelity: rtkpos suppresses the intermediate single solution before
        PPP unless out-outsingle is enabled; a failed PPP then outputs SOLQ_NONE
        rather than leaking the SPP seed as a solution-quality result. */
        if self.prcopt.outsingle == 0 {
            self.sol.stat = SOLQ_NONE;
        }

        let nf = self.prcopt.nf.clamp(1, 2) as usize;
        let sysbit = |sys: NavSys| -> i32 {
            match sys {
                NavSys::Gps => 0x01,
                NavSys::Sbs => 0x02,
                NavSys::Glo => 0x04,
                NavSys::Gal => 0x08,
                NavSys::Qzs => 0x10,
                NavSys::Cmp => 0x20,
                NavSys::Irn => 0x40,
            }
        };
        let rover: Vec<&mrtk_rtcm::msm::Obsd> = obs
            .data
            .iter()
            .take(obs.n)
            .filter(|d| d.rcv == 1)
            .filter(|d| {
                satno2sysprn(d.sat).is_some_and(|(sys, _)| self.prcopt.navsys & sysbit(sys) != 0)
            })
            .filter(|d| {
                !(1..=mrtk_ppp::ppp::MAXSAT as i32).contains(&d.sat)
                    || self.prcopt.exsats[(d.sat - 1) as usize] == 0
            })
            .collect();

        let iono_corr = self.nav.pppiono.as_mut().map(|p| {
            let rr = [self.sol.rr[0], self.sol.rr[1], self.sol.rr[2]];
            mrtk_nav::pppiono::miono_get_corr(&rr, p);
            p.corr.clone()
        });

        let reference = if self.prcopt.sateph == 4 {
            mrtk_models::ssrpos::SsrReference::Com
        } else {
            mrtk_models::ssrpos::SsrReference::Apc
        };
        let mut ppp_obs = Vec::new();
        let mut rs = Vec::new();
        let mut vel = Vec::new();
        let mut dts = Vec::new();
        let mut var_rs = Vec::new();
        for d in rover {
            let idx = (d.sat - 1) as usize;
            if idx >= crate::svr::MAXSAT {
                continue;
            }
            let pos = mrtk_models::ssrpos::satposs_ssr(
                obs.data[0].time,
                d.time,
                d.sat,
                &d.p,
                &self.nav,
                &self.nav_ssr_ch[idx],
                reference,
                None,
                Some(&self.prcopt.sigplan),
            );
            /* fidelity: upstream pppos receives every rover observation and
            runs udstate_ppp before residual-row exclusion. Rows whose SSR
            position/clock are unavailable keep zero geometry here so ppp_res
            excludes them, but they still participate in udbias/udiono slip,
            outage and initialization bookkeeping. */
            ppp_obs.push(crate::ppp_realtime::obsd_to_ppp_obs(d, nf));
            if !pos.ok {
                rs.push([0.0; 3]);
                vel.push([0.0; 3]);
                dts.push(0.0);
                var_rs.push(0.0);
            } else {
                rs.push([pos.rs[0], pos.rs[1], pos.rs[2]]);
                vel.push([pos.rs[3], pos.rs[4], pos.rs[5]]);
                dts.push(pos.dts[0]);
                var_rs.push(pos.var);
            }
        }

        let out = {
            let Some(ppp) = self.ppp_engine.as_mut() else {
                return sppok;
            };
            ppp.glo_fcn.fill(0);
            for g in &self.nav.geph {
                if g.sat > 0 && (g.sat as usize) <= mrtk_ppp::ppp::MAXSAT {
                    ppp.glo_fcn[(g.sat - 1) as usize] = g.frq + 8;
                }
            }
            let obs_refs: Vec<&mrtk_io::rinex_obs::Obs> = ppp_obs.iter().collect();
            let rr0 = [self.sol.rr[0], self.sol.rr[1], self.sol.rr[2]];
            let mut dtr = [0.0; mrtk_ppp::ppp::NC];
            dtr.copy_from_slice(&self.spp_dtr[..mrtk_ppp::ppp::NC]);
            mrtk_ppp::ppp::ppp_epoch(
                ppp,
                obs.data[0].time,
                &obs_refs,
                &rs,
                &vel,
                &dts,
                &var_rs,
                &rr0,
                &dtr,
                iono_corr.as_ref(),
                Some(&self.nav_ssr_ch[..crate::svr::MAXSAT]),
            )
        };
        let Some((pos, quality)) = out else {
            /* fidelity: pppos failure leaves the pre-PPP solution state in rtk->sol */
            return sppok;
        };

        let mut ns = 0i32;
        if let Some(ppp) = self.ppp_engine.as_mut() {
            for o in &ppp_obs {
                let si = (o.sat - 1) as usize;
                if si >= ppp.ssat.len() {
                    continue;
                }
                for (f, vs) in ppp.ssat[si]
                    .vsat
                    .iter()
                    .enumerate()
                    .take(nf.min(mrtk_ppp::ppp::NFREQ))
                {
                    if *vs == 0 {
                        continue;
                    }
                    if f == 0 {
                        ns += 1;
                    }
                }
            }
            let mut rr = self.sol.rr;
            rr[..3].copy_from_slice(&pos);
            self.sol = Sol {
                time: self.sol.time,
                rr,
                qr: ppp.prev_qr,
                qv: [0.0; 6],
                stat: if ns < 4 { SOLQ_NONE } else { quality as i32 },
                ns,
                age: ppp.age as f64,
                ratio: ppp.ratio as f64,
                refid: 0,
            };
        }
        true
    }

    /// fidelity: detslp_discnt. Consume each correction channel's packed CLAS
    /// phase-discontinuity counters after update_global/update_local and before
    /// zdres. A changed counter re-initializes the phase bias when the raw
    /// carrier/code measurement exists, otherwise clears the state so udbias
    /// initializes it when the measurement returns.
    fn detect_clas_phase_discontinuity(
        &mut self,
        meas_obs: &[mrtk_ppprtk::meas::MeasObs],
        nch: usize,
        nf: usize,
    ) {
        let Some(engine) = self.ppprtk_engine.as_mut() else {
            return;
        };
        let Some(channels) = self.clas.as_ref() else {
            return;
        };
        let nf = nf.min(3);
        let plan = self.prcopt.sigplan;
        let mut obsf = vec![Vec::new(); nf];
        for f in 0..nf {
            for o in meas_obs.iter().take(MAXOBS_POS) {
                let lam = mrtk_io::sig::satno2sysprn(o.sat)
                    .map(|(sys, _)| {
                        let sysc = match sys {
                            NavSys::Gps => 0x01,
                            NavSys::Glo => 0x04,
                            NavSys::Gal => 0x08,
                            NavSys::Qzs => 0x10,
                            NavSys::Cmp => 0x20,
                            NavSys::Sbs => 0x40,
                            _ => 0,
                        };
                        if sysc == 0 {
                            0.0
                        } else {
                            mrtk_io::sigplan::sat_lambda(sysc, f, ' ', 0, Some(&plan))
                        }
                    })
                    .unwrap_or(0.0);
                obsf[f].push((o.sat, o.l[f], o.p[f], lam));
            }
        }

        for o in meas_obs.iter().take(MAXOBS_POS) {
            if !(1..=crate::svr::MAXSAT as i32).contains(&o.sat) {
                continue;
            }
            let Some((sys_enum, _)) = satno2sysprn(o.sat) else {
                continue;
            };
            let sysc = match sys_enum {
                NavSys::Gps => 0x01,
                NavSys::Glo => 0x04,
                NavSys::Gal => 0x08,
                NavSys::Qzs => 0x10,
                NavSys::Cmp => 0x20,
                NavSys::Sbs => 0x40,
                _ => 0,
            };
            let isat = (o.sat - 1) as usize;
            for f in 0..nf {
                let mut reset = false;
                for ch in 0..nch.min(2) {
                    let Some(channel) = channels.get(ch) else {
                        continue;
                    };
                    let ssr = &self.nav_ssr_ch[ch * crate::svr::MAXSAT + isat];
                    if ssr.t0[5].sec == 0 && ssr.t0[5].frac == 0.0 {
                        continue;
                    }
                    let smode = mrtk_clas::osrutil::bias_smode(
                        &channel.current.smode[isat],
                        sysc,
                        o.code[f] as i32,
                        &ssr.pbias,
                        mrtk_clas::ssr::CSSR_INVALID_VALUE,
                    );
                    if smode <= 0 {
                        continue;
                    }
                    let cur = ssr.discnt[(smode - 1) as usize] as u8;
                    if mrtk_ppprtk::detslp::update_discnt(&mut engine.discnt[ch][isat][f], cur) {
                        reset = true;
                    }
                }
                if !reset {
                    continue;
                }
                let lam = obsf[f]
                    .iter()
                    .find(|(sat, _, _, _)| *sat == o.sat)
                    .map(|(_, _, _, lam)| *lam)
                    .unwrap_or(0.0);
                if o.l[f] != 0.0 && o.p[f] != 0.0 && lam != 0.0 {
                    let layout = engine.layout.clone();
                    let nx = layout.nx();
                    let mut locks: Vec<i32> = engine
                        .ssat
                        .iter()
                        .map(|ss| ss.lock.get(f).copied().unwrap_or(0))
                        .collect();
                    let mut pbreset: Vec<bool> = engine
                        .ssat
                        .iter()
                        .map(|ss| ss.pbreset.get(f).copied().unwrap_or(false))
                        .collect();
                    mrtk_ppprtk::udstate::set_init_pb(
                        &mut engine.x,
                        &mut engine.p,
                        &layout,
                        nx,
                        &obsf[f],
                        o.sat,
                        f,
                        if self.prcopt.std[0] > 0.0 {
                            self.prcopt.std[0]
                        } else {
                            100.0
                        },
                        self.prcopt.minlock,
                        &mut locks,
                        &mut pbreset,
                    );
                    for (ss, (&lock, &reset)) in
                        engine.ssat.iter_mut().zip(locks.iter().zip(pbreset.iter()))
                    {
                        if f < ss.lock.len() {
                            ss.lock[f] = lock;
                        }
                        if f < ss.pbreset.len() {
                            ss.pbreset[f] = reset;
                        }
                    }
                } else {
                    let layout = engine.layout.clone();
                    let nx = layout.nx();
                    let ib = layout.ib(o.sat as usize, f);
                    if ib < nx {
                        mrtk_ppprtk::state::initx(&mut engine.x, &mut engine.p, nx, 0.0, 0.0, ib);
                    }
                    if isat < engine.ssat.len() && f < engine.ssat[isat].lock.len() {
                        engine.ssat[isat].lock[f] = -self.prcopt.minlock;
                    }
                }
                if isat < engine.ssat.len() && f < engine.ssat[isat].slip.len() {
                    engine.ssat[isat].slip[f] |= 1;
                }
            }
        }
    }

    /// fidelity: PMODE_PPP_RTK branch of rtkpos. The rover SPP seed is computed
    /// first; correction preparation, zero-difference measurement assembly and
    /// the persistent PPP-RTK filter then consume the same epoch. Single-channel
    /// and upstream l6mrg correction-owned measurement lanes share this shell.
    /// Satellite PCO remains a documented later-layer gap rather than a silent
    /// approximation.
    pub fn rtkpos_ppprtk(&mut self, obs: &Obs) -> bool {
        if self.prcopt.mode != PMODE_PPP_RTK {
            return false;
        }
        if obs.n == 0 {
            self.sol.stat = SOLQ_NONE;
            return false;
        }
        let sppok = self.spp_seed(obs);
        if !sppok && self.prcopt.dynamics == 0 {
            self.sol.stat = SOLQ_NONE;
            return false;
        }
        let single_stat = if sppok { SOLQ_SINGLE } else { SOLQ_NONE };
        let sol_time = self.sol.time;
        let t = obs.data[0].time.sec as f64 + obs.data[0].time.frac;
        if let Some(engine) = self.ppprtk_engine.as_mut() {
            engine.tt = if engine.prev_time == 0.0 {
                0.0
            } else {
                t - engine.prev_time
            };
            mrtk_ppprtk::engine::apply_maxobsloss_reset(engine, self.prcopt.maxobsloss_s);
        }
        if self.treset.sec == 0 {
            self.treset = obs.data[0].time;
        }
        if self.prcopt.regularly != 0
            && obs.data[0].time.timediff(&self.treset).abs() >= self.prcopt.regularly as f64
        {
            if let Some(engine) = self.ppprtk_engine.as_mut() {
                engine.x.fill(0.0);
                engine.float_count = 0;
                engine.tupd_gps_s = 0.0;
                // rtkpos recomputes tt from sol.time on the next epoch even
                // though this early return skipped udstate.
                engine.prev_time = t;
            }
            self.clas_filreset = false;
            self.treset = obs.data[0].time;
            // upstream rtkpos drops the Single fallback when this epoch's SPP
            // seed itself failed (including TDCP jump rejection).
            self.sol.stat = if sppok { SOLQ_SINGLE } else { SOLQ_NONE };
            self.sol.refid = 0;
            return true;
        }
        let meas_obs = self.rover_meas_obs(obs);
        /* fidelity: upstream passes opt->snrmask into clas_osr_zdres. The
        stateful assembler owns this run-static rover mask; only rover rows are
        assembled in the CLAS OSR lane. */
        self.meas_asm.snrmask = mrtk_core::misc::SnrMask {
            ena: [
                self.prcopt.snrmask.ena[0] != 0,
                self.prcopt.snrmask.ena[1] != 0,
            ],
            mask: self.prcopt.snrmask.mask,
        };
        self.meas_asm.l2c_shift_cycles = if self.prcopt.phasshft == 1 {
            self.l2c
                .as_ref()
                .map(|table| table.bias(&self.prcopt.rectype[0]))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let (raw_bias_obs, raw_slip_obs, raw_ud_sats) =
            mrtk_ppprtk::meas::MeasAssembler::udstate_obs(&meas_obs, &self.prcopt.sigplan);
        let elmin = self.prcopt.elmin;
        let nf = self.prcopt.nf.clamp(1, 3) as usize;
        let err_phase = if self.prcopt.err[1] > 0.0 {
            self.prcopt.err[1]
        } else {
            0.01
        };
        let err_el = if self.prcopt.err[2] > 0.0 {
            self.prcopt.err[2]
        } else {
            0.005
        };
        let eratio0 = if self.prcopt.eratio[0] > 0.0 {
            self.prcopt.eratio[0]
        } else {
            50.0
        };
        let plan_for_var = self.prcopt.sigplan;
        let varerr = move |sys: i32, el: f64, ty: i32, fidx: i32| -> f64 {
            let sinel = el.sin().max(0.1);
            let fact = if ty == 1 { eratio0 } else { 1.0 };
            let a = fact * err_phase;
            let b = fact * err_el;
            let mut v = a * a + b * b / (sinel * sinel);
            if ty == 0 && fidx > 0 {
                let fnum = mrtk_io::sigplan::freq_idx2freq_num(
                    sys as u32,
                    fidx as usize,
                    Some(&plan_for_var),
                );
                if fnum == 2 {
                    v *= (2.55f64 / 1.55).powi(2);
                }
            }
            v
        };
        let mut inp = mrtk_ppprtk::engine::EpochInput {
            adaptive_iono: self.prcopt.ionoopt == 9,
            forgetion: if self.prcopt.forgetion > 0.0 {
                self.prcopt.forgetion
            } else {
                0.3
            },
            afgainion: if self.prcopt.afgainion > 0.0 {
                self.prcopt.afgainion
            } else {
                3.0
            },
            elmaskhold: self.prcopt.elmaskhold,
            varholdamb: if self.prcopt.varholdamb > 0.0 {
                self.prcopt.varholdamb
            } else {
                0.001
            },
            partial_ar: self.prcopt.posopt[6] != 0,
            dynamics: self.prcopt.dynamics != 0,
            time_gps_s: t,
            sol_rr: self.sol.rr,
            obs: raw_ud_sats,
            bias_obs: raw_bias_obs,
            slip_obs: raw_slip_obs,
            tropmapf_base: Vec::new(),
            posopt: self.prcopt.posopt,
            ddopt: mrtk_ppprtk::ddres::DdresOpt {
                nf,
                iono_est: true,
                trop_est: self.prcopt.tropopt >= 3,
                trop_estg: self.prcopt.tropopt == 4,
                glomodear: self.prcopt.glomodear,
                qzsmodear: self.prcopt.qzsmodear,
                lam_carr0: CLIGHT / 1.57542e9,
                elmaskar: self.prcopt.elmaskar,
            },
            varerr: &varerr,
            udion_params: mrtk_ppprtk::udstate::UdionParams {
                std1: if self.prcopt.std[1] > 0.0 {
                    self.prcopt.std[1]
                } else {
                    0.01
                },
                prn1: if self.prcopt.prn[1] > 0.0 {
                    self.prcopt.prn[1]
                } else {
                    1e-3
                },
                prnionomax: if self.prcopt.prnionomax > 0.0 {
                    self.prcopt.prnionomax
                } else {
                    0.05
                },
                maxout: self.prcopt.maxout.max(1) as u32,
                adaptive: self.prcopt.ionoopt == 9,
            },
            udbias_params: mrtk_ppprtk::udstate::UdbiasParams {
                maxout: self.prcopt.maxout.max(1) as u32,
                minlock: self.prcopt.minlock.max(0),
                prn0: if self.prcopt.prn[0] > 0.0 {
                    self.prcopt.prn[0]
                } else {
                    1e-3
                },
                std0: if self.prcopt.std[0] > 0.0 {
                    self.prcopt.std[0]
                } else {
                    100.0
                },
                modear_inst: false,
                ionoopt_iflc: self.prcopt.ionoopt == IONOOPT_IFLC,
            },
            std2_trop: if self.prcopt.std[2] > 0.0 {
                self.prcopt.std[2]
            } else {
                0.005
            },
            prn2_trop: if self.prcopt.prn[2] > 0.0 {
                self.prcopt.prn[2]
            } else {
                1e-4
            },
            trop_estg: self.prcopt.tropopt == 4,
            stats_tconstiono: if self.prcopt.stats_tconstiono > 0.0 {
                self.prcopt.stats_tconstiono
            } else {
                100.0
            },
            thresslip: if self.prcopt.thresslip > 0.0 {
                self.prcopt.thresslip
            } else {
                0.05
            },
            elmaskar: self.prcopt.elmaskar,
            glomodear: self.prcopt.glomodear,
            qzsmodear: self.prcopt.qzsmodear,
            thresar: if self.prcopt.thresar[0] > 0.0 {
                self.prcopt.thresar[0]
            } else {
                3.0
            },
            alphaar: self.prcopt.alphaar.clamp(0, 4) as usize,
            thres_fix: if self.prcopt.maxinno_ext[4] > 0.0 {
                self.prcopt.maxinno_ext[4]
            } else {
                5.0
            },
            posvar_ar_gate: self.prcopt.thresar[1],
            maxinno: if self.prcopt.maxinno > 0.0 {
                self.prcopt.maxinno
            } else {
                30.0
            },
            maxinno_ext: self.prcopt.maxinno_ext,
            minamb: self.prcopt.minamb.max(1) as usize,
            // fidelity: realtime CLAS input is causal; correction maturity must
            // emerge from arrival/bank scheduling, not from the batch harness's
            // lookahead-emulation gate.
            corrmat_t: 0.0,
            floatcnt: self.prcopt.floatcnt,
            maxobsloss_s: self.prcopt.maxobsloss_s,
            reassemble: None,
        };

        // fidelity: udstate_ppp runs on every rover epoch before grid/correction
        // retrieval, even when the correction bank cannot yet supply a usable
        // snapshot. This warmup propagates the kinematic position/iono/trop/bias
        // states. When correction retrieval succeeds but residual formation
        // still fails, the upstream measurement epilogue resets those states
        // unless the short correction-gap bridge is active.
        self.consume_clas_filreset();
        let (outc0, corr_gap_bridge) = {
            let Some(engine) = self.ppprtk_engine.as_mut() else {
                self.sol.stat = SOLQ_NONE;
                return false;
            };
            let outc0: Vec<Vec<u32>> = engine.ssat.iter().map(|s| s.outc.clone()).collect();
            let bridge = engine.tupd_gps_s != 0.0
                && engine.x[0] != 0.0
                && (t - engine.tupd_gps_s).abs() <= mrtk_ppprtk::engine::CLAS_GAP_BRIDGE + 0.005;
            mrtk_ppprtk::engine::ppp_rtk_time_update(engine, &inp);
            (outc0, bridge)
        };
        let restore_gap_outc = |engine: &mut mrtk_ppprtk::engine::PppRtkEngine| {
            if corr_gap_bridge {
                restore_outc_gap(engine, &meas_obs, &outc0, nf);
            }
        };
        let filter_rr = self
            .ppprtk_engine
            .as_ref()
            .map(|e| [e.x[0], e.x[1], e.x[2]])
            .unwrap_or([0.0; 3]);
        let rr3 = if filter_rr.iter().any(|v| *v != 0.0) {
            filter_rr
        } else {
            [self.sol.rr[0], self.sol.rr[1], self.sol.rr[2]]
        };
        let pos = ecef2pos(&rr3);
        let nch = if self.prcopt.l6mrg != 0 { 2 } else { 1 };
        /* fidelity: upstream fetches every active L6 channel with OR semantics,
        then hands both channel-owned zdres lanes to merge ddres. */
        let corrections_ready =
            self.prepare_clas_corrections([pos[0], pos[1]], t, nch, self.prcopt.l6mrg != 0);
        if corrections_ready {
            self.check_clas_facility(nch);
            self.detect_clas_phase_discontinuity(&meas_obs, nch, nf);
        }
        let empty_erp = mrtk_io::erp::Erp::default();
        let erp = self.erp.as_ref().unwrap_or(&empty_erp);
        let mut epochs = Vec::new();
        for ch in 0..nch {
            if !corrections_ready {
                break;
            }
            let Some((corr, grid)) = self.clas_correction_snapshot(ch) else {
                continue;
            };
            let tidecorr = mrtk_ppprtk::meas::TideCfg {
                mode: self.prcopt.tidecorr,
                station_odisp: if self.prcopt.odisp[0].iter().any(|v| *v != 0.0) {
                    Some(self.prcopt.odisp[0].as_slice())
                } else {
                    None
                },
                oloads: Some(self.oloads.as_slice()),
                erp: Some(erp),
            };
            let epoch = {
                let nav = &self.nav;
                let plan = &self.prcopt.sigplan;
                let rcv_pcv = self.rcv_pcv.as_ref();
                let isb = self.isb.as_ref();
                let ssat_state = self.ppprtk_engine.as_ref().map(|e| e.ssat.clone());
                self.meas_asm.assemble_epoch_ch(
                    ch,
                    &meas_obs,
                    &corr,
                    &grid,
                    nav,
                    plan,
                    rr3,
                    elmin,
                    &tidecorr,
                    self.prcopt.posopt,
                    rcv_pcv,
                    isb,
                    ssat_state.as_deref(),
                    self.prcopt.nf.max(1) as usize,
                )
            };
            if let Some(epoch) = epoch {
                epochs.push((ch, epoch));
            }
        }
        if epochs.is_empty() {
            if let Some(engine) = self.ppprtk_engine.as_mut() {
                restore_gap_outc(engine);
                if corrections_ready {
                    write_failed_meas_solution(&mut self.sol, engine);
                    reset_failed_meas_states(engine, inp.dynamics, corr_gap_bridge);
                }
            }
            /* fidelity: once correction retrieval succeeds, upstream still reaches
            the PPP-RTK epilogue even when zdres forms no measurement rows; the
            SSR age is written there although the solution remains single. */
            if corrections_ready {
                self.sol.age = ppprtk_correction_age(obs, &self.nav_ssr_ch, nch);
            }
            self.sol.stat = single_stat;
            return true;
        }
        let mut ch_epochs: Vec<Option<mrtk_ppprtk::meas::MeasEpoch>> =
            (0..2).map(|_| None).collect();
        for (ch, epoch) in epochs {
            ch_epochs[ch] = Some(epoch);
        }
        let merge_ready =
            self.prcopt.l6mrg != 0 && ch_epochs[0].is_some() && ch_epochs[1].is_some();
        let same_facility = self.clas_same_facility();
        let first_epoch = if merge_ready {
            ch_epochs[0].as_ref().unwrap()
        } else {
            ch_epochs.iter().flatten().next().unwrap()
        };
        let reasm_data = first_epoch.reasm.clone();
        let tide_disp = first_epoch.tide_disp;
        let time = obs.data[0].time;
        let reasm_closure = move |rr_new: &[f64; 3],
                                  ssat: &[mrtk_ppprtk::resamb::SsatAr]|
              -> Vec<mrtk_ppprtk::ddres::DdresObs> {
            mrtk_ppprtk::meas::MeasAssembler::reassemble(
                &reasm_data,
                *rr_new,
                tide_disp,
                elmin,
                time,
                ssat,
            )
            .0
        };
        if merge_ready {
            let ep0 = ch_epochs[0].as_ref().unwrap();
            let ep1 = ch_epochs[1].as_ref().unwrap();
            let mut union_obs = Vec::new();
            for raw in &meas_obs {
                if union_obs
                    .iter()
                    .any(|u: &mrtk_ppprtk::ddres::DdresObs| u.sat == raw.sat)
                {
                    continue;
                }
                if let Some(o) = ep0
                    .obs
                    .iter()
                    .find(|o| o.sat == raw.sat)
                    .or_else(|| ep1.obs.iter().find(|o| o.sat == raw.sat))
                {
                    union_obs.push(o.clone());
                }
            }
            inp.obs = union_obs;
            // fidelity: keep bias_obs as the raw rover measurements captured
            // before correction assembly. udbias/udion have already consumed
            // them, and merge-mode set_init_pb must use the same raw input.
            inp.slip_obs = ep0.slip_obs.clone();
            inp.tropmapf_base = ep0.tropmapf_base.clone();
        } else {
            inp.obs = first_epoch.obs.clone();
            inp.slip_obs = first_epoch.slip_obs.clone();
            inp.tropmapf_base = first_epoch.tropmapf_base.clone();
        }
        inp.reassemble = Some(&reasm_closure);

        let merge_input = if merge_ready {
            let ep0 = ch_epochs[0].as_ref().unwrap();
            let ep1 = ch_epochs[1].as_ref().unwrap();
            let reasm_data_ch = [ep0.reasm.clone(), ep1.reasm.clone()];
            let tide_disp_ch = [ep0.tide_disp, ep1.tide_disp];
            let reasm_multi_closure = move |rr_new: &[f64; 3],
                                            ssat: &[mrtk_ppprtk::resamb::SsatAr]|
                  -> Vec<Vec<mrtk_ppprtk::ddres::DdresObs>> {
                reasm_data_ch
                    .iter()
                    .zip(tide_disp_ch.iter())
                    .map(|(data, tide)| {
                        mrtk_ppprtk::meas::MeasAssembler::reassemble(
                            data, *rr_new, *tide, elmin, time, ssat,
                        )
                        .0
                    })
                    .collect()
            };
            Some((
                reasm_multi_closure,
                mrtk_ppprtk::engine::MergeEpochInput {
                    obs_ch: vec![ep0.obs.clone(), ep1.obs.clone()],
                    tropmapf_base_ch: vec![ep0.tropmapf_base.clone(), ep1.tropmapf_base.clone()],
                    rover_order: meas_obs.iter().map(|o| o.sat).collect(),
                    mode: self.prcopt.l6mrg,
                    same_facility,
                    reassemble: None,
                },
            ))
        } else {
            None
        };
        {
            let Some(engine) = self.ppprtk_engine.as_mut() else {
                self.sol.stat = SOLQ_NONE;
                return false;
            };
            if let Some((reasm_multi_closure, mut merge_input)) = merge_input {
                merge_input.reassemble = Some(&reasm_multi_closure);
                mrtk_ppprtk::engine::ppp_rtk_epoch_multi_after_time_update(
                    engine,
                    &inp,
                    &merge_input,
                );
            } else {
                mrtk_ppprtk::engine::ppp_rtk_epoch_after_time_update(engine, &inp);
            }
        }
        let engine = self.ppprtk_engine.as_ref().unwrap();
        let correction_age = ppprtk_correction_age(obs, &self.nav_ssr_ch, nch);
        if engine.sol.stat == mrtk_ppprtk::engine::SOLQ_NONE {
            /* fidelity: when the PPP-RTK final solution-write epilogue is
            reached, upstream exposes the SSR age and pre-reset filter position
            even for a failed measurement epoch; only the status/refid fall back.
            Early correction-retrieval returns never reach that epilogue and keep
            the SPP seed position. */
            self.sol.age = correction_age;
            self.sol.ns =
                ppprtk_failed_solution_ns(self.sol.ns, engine.sol_ns_from_measurement_update());
            if engine.sol_position_written() {
                self.sol.rr = ppprtk_solution_rr_with_position(self.sol.rr, &engine.sol.rr);
                self.sol.qr = engine.sol.qr;
            }
            self.sol.stat = single_stat;
            save_ppprtk_output_epilogue_if_reached(self.ppprtk_engine.as_mut().unwrap(), obs, nf);
            return true;
        }
        let nx = engine.layout.nx();
        let fixed = engine.sol.stat == mrtk_ppprtk::engine::SOLQ_FIX && engine.na_ar >= 3;
        let mut qr = [0.0; 6];
        if fixed {
            let na = engine.na_ar;
            if engine.pa.len() >= na * na {
                qr = [
                    engine.pa[0],
                    engine.pa[1 + na],
                    engine.pa[2 + 2 * na],
                    engine.pa[1],
                    engine.pa[1 + 2 * na],
                    engine.pa[2],
                ];
            }
        } else if nx >= 3 && engine.p.len() >= nx * nx {
            qr = [
                engine.p[0],
                engine.p[1 + nx],
                engine.p[2 + 2 * nx],
                engine.p[nx],
                engine.p[1 + 2 * nx],
                engine.p[2 * nx],
            ];
        }
        let rr_state = if fixed { &engine.xa } else { &engine.x };
        let refid = self.current_clas_refid(nch);
        self.sol = Sol {
            time: sol_time,
            rr: ppprtk_solution_rr_with_position(self.sol.rr, rr_state),
            qr,
            qv: [0.0; 6],
            stat: engine.sol.stat,
            ns: engine.sol.ns as i32,
            age: correction_age,
            ratio: engine.sol.ratio,
            refid,
        };
        save_ppprtk_output_epilogue_if_reached(self.ppprtk_engine.as_mut().unwrap(), obs, nf);
        true
    }

    /// fidelity: check_clas_facility. Only a live current correction carries a
    /// facility id; a missing channel keeps its last value so a correction gap
    /// is not mistaken for another facility change.
    fn check_clas_facility(&mut self, nch: usize) {
        let Some(channels) = self.clas.as_ref() else {
            return;
        };
        for ch in 0..nch.min(channels.len()).min(2) {
            if !channels[ch].current.in_use {
                continue;
            }
            let facility = channels[ch].current.facility;
            if self.clas_lastfac[ch] != facility {
                if self.clas_lastfac[ch] != -1 {
                    self.clas_filreset = true;
                }
                self.clas_lastfac[ch] = facility;
            }
        }
    }

    /// fidelity: check_same_fac. A cleared/missing current snapshot falls back
    /// to clas_lastfac; when no facility has ever been observed the zeroed
    /// current entry is used, exactly as upstream's conditional expression.
    fn clas_same_facility(&self) -> bool {
        let Some(channels) = self.clas.as_ref() else {
            return false;
        };
        let mut fac = [0; 2];
        for ch in 0..2 {
            let current = channels
                .get(ch)
                .map(|c| (c.current.in_use, c.current.facility))
                .unwrap_or((false, 0));
            fac[ch] = if current.0 || self.clas_lastfac[ch] < 0 {
                current.1
            } else {
                self.clas_lastfac[ch]
            };
        }
        fac[0] == fac[1]
    }

    /// fidelity: nav.filreset is set after correction retrieval in the epoch
    /// that detects a facility change, but the filter reset itself happens at
    /// the next rover epoch before udstate. Upstream zeroes x only; covariance
    /// is rebuilt through the x==0 initialization paths.
    fn consume_clas_filreset(&mut self) {
        if !self.clas_filreset {
            return;
        }
        if let Some(engine) = self.ppprtk_engine.as_mut() {
            if self.prcopt.dynamics != 0 {
                engine.x.fill(0.0);
            } else {
                for v in engine.x.iter_mut().skip(engine.layout.np) {
                    *v = 0.0;
                }
            }
            engine.sol.stat = mrtk_ppprtk::engine::SOLQ_FLOAT;
            engine.tupd_gps_s = 0.0;
        }
        self.clas_filreset = false;
    }

    /// fidelity: clas_nmea_refid over the active current-correction channels
    fn current_clas_refid(&self, nch: usize) -> i32 {
        let channels: Vec<(bool, i32, i32)> = self
            .clas
            .as_ref()
            .map(|chs| {
                chs.iter()
                    .map(|ch| (ch.current.in_use, ch.current.l6prn, ch.current.facility))
                    .collect()
            })
            .unwrap_or_default();
        mrtk_clas::health::clas_nmea_refid(&channels, nch)
    }

    /// fidelity: saveoutbuf — append as much solution text as fits in the
    /// output peek buffer; upstream silently truncates the tail when full
    fn saveoutbuf(&mut self, buff: &[u8], index: usize) {
        let used = self.nsb[index].max(0) as usize;
        let room = self.sbuf[index].len().saturating_sub(used);
        let n = buff.len().min(room);
        if n > 0 {
            self.sbuf[index][used..used + n].copy_from_slice(&buff[..n]);
            self.nsb[index] += n as i32;
        }
    }

    /// fidelity: writesol LLH lane — write both solution streams, mirror into
    /// their peek buffers and append the solution ring. SOLF_STAT/outsolexs are
    /// later output-format lanes; default rtkrcv LLH output is complete here.
    /// fidelity: upstream outsolexs consumes svr->rtk.ssat. Rust realtime owns
    /// per-engine satellite status, so the extended sentences read the engine
    /// that produces the current positioning mode's solution. Modes without a
    /// persistent engine ssat (e.g. SPP-only) emit no satellites here yet.
    fn nmea_ssat(&self) -> Vec<NmeaSsat> {
        const SNR_UNIT: f64 = 0.001;
        let mut out = vec![NmeaSsat::default(); crate::svr::MAXSAT];
        if matches!(self.prcopt.mode, PMODE_PPP_RTK | PMODE_VRS_RTK) {
            if let Some(engine) = self.ppprtk_engine.as_ref() {
                for (i, s) in engine.ssat.iter().enumerate().take(out.len()) {
                    out[i] = NmeaSsat {
                        vs: s.vs,
                        azel: [s.az, s.el],
                        snr: s.snr.first().copied().unwrap_or(0) as f64 * SNR_UNIT,
                    };
                }
            }
        } else if self.prcopt.mode >= PMODE_PPP_KINEMA {
            if let Some(ppp) = self.ppp_engine.as_ref() {
                for (i, s) in ppp.ssat.iter().enumerate().take(out.len()) {
                    out[i] = NmeaSsat {
                        vs: s.vs,
                        azel: s.azel,
                        snr: s.snr[0] as f64 * SNR_UNIT,
                    };
                }
            }
        }
        out
    }

    pub fn writesol(&mut self) {
        // fidelity: upstream writesol writes the primary solution body followed
        // by the extended GSA/GSV block to each output stream. The extended
        // sentences consume the ssat of the engine that produced the solution.
        let ssat = self.nmea_ssat();
        for i in 0..2 {
            let text = outsols(&self.sol, &self.solopt[i]);
            let stream_index = i + 3;
            strwrite(&mut self.stream[stream_index], text.as_bytes());
            self.saveoutbuf(text.as_bytes(), i);
            let ext = outsolexs(&self.sol, &ssat, &self.solopt[i]);
            strwrite(&mut self.stream[stream_index], ext.as_bytes());
            self.saveoutbuf(ext.as_bytes(), i);
        }
        if self.nsol < MAXSOLBUF as i32 {
            self.solbuf[self.nsol as usize] = self.sol;
            self.nsol += 1;
        }
    }

    /// fidelity: rover-epoch scheduling lane of rtksvrthread. For every newly
    /// decoded rover epoch, merge the newest base epoch, run the positioning
    /// engine, adjust the replay clock and write non-empty solutions. Returns
    /// the number of rover epochs counted by the CPU-overload guard. Upstream
    /// increments this counter but does not actually drop the remaining epochs.
    pub fn process_positioning(&mut self, fobs: [usize; 3], tick: u64) -> usize {
        let mut outage = 0usize;
        for i in 0..fobs[0] {
            if self.obs[i].n == 0 {
                continue;
            }
            let obs = self.merged_epoch(i);
            let solved = if self.prcopt.mode == PMODE_PPP_RTK {
                self.rtkpos_ppprtk(&obs)
            } else if matches!(
                self.prcopt.mode,
                PMODE_PPP_KINEMA | PMODE_PPP_STATIC | PMODE_PPP_FIXED
            ) {
                self.rtkpos_ppp(&obs)
            } else {
                self.rtkpos_single(&obs)
            };
            self.write_solution_stat();
            if solved && self.sol.stat != SOLQ_NONE {
                let tt = tickget().saturating_sub(tick) as f64 / 1000.0 + DTTOL;
                timeset(self.sol.time.timeadd(tt).gpst2utc());
                self.writesol();
            }
            /* upstream counts the remaining epochs as overload outages but,
            despite its comment, does not break out of the rover loop */
            if tickget().saturating_sub(tick) >= self.cycle.max(1) as u64 {
                outage += fobs[0] - i - 1;
            }
        }
        self.prcout += outage as i32;
        outage
    }

    /// fidelity: writesolhead for the two solution streams during rtksvrstart
    pub fn write_solution_headers(&mut self) {
        for i in 0..2 {
            let head = outsolheads(&self.solopt[i]);
            strwrite(&mut self.stream[i + 3], head.as_bytes());
        }
    }
}

/// solver state array shape used by mrtk-spp; exported for the server struct
/// without exposing the engine's internal indexing to callers
pub const SPP_NX: usize = NX;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rover_spp_obs_igs_iflc_falls_back_to_higher_slot_when_slot1_is_absent() {
        let mut svr = RtkSvr::new();
        svr.prcopt.mode = PMODE_PPP_KINEMA;
        svr.prcopt.navsys = 1;
        svr.prcopt.nf = 2;
        svr.prcopt.correction = 1;
        let mut obs = mrtk_rtcm::msm::Obs {
            n: 1,
            ..Default::default()
        };
        obs.data[0].time = mrtk_core::time::Gtime {
            sec: 1796365217,
            frac: 0.0,
        };
        obs.data[0].sat = 1;
        obs.data[0].rcv = 1;
        obs.data[0].p[0] = 20_000_000.0;
        obs.data[0].code[0] = mrtk_rtcm::msm::CODE_L1C;
        obs.data[0].p[2] = 20_000_100.0;
        obs.data[0].code[2] = mrtk_rtcm::msm::CODE_L5X;
        obs.data[0].snr[2] = 45_000;

        let got = svr.rover_spp_obs(&obs);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].freq2_idx, 2);
        assert_eq!(got[0].code2, mrtk_rtcm::msm::CODE_L5X);
        assert_eq!(got[0].p2, 20_000_100.0);
        assert_eq!(got[0].snr2, 45.0);
    }

    #[test]
    fn spp_seed_restarts_xyz_from_solution_and_clock_states_from_zero() {
        /* fidelity: estpos initializes x[0..3] from sol->rr every epoch. The
        realtime PPP lane therefore warm-starts from the previous PPP solution,
        not from the stale pre-PPP SPP state retained in the solver scratch. */
        let mut svr = RtkSvr::new();
        svr.prcopt.mode = PMODE_PPP_KINEMA;
        svr.prcopt.navsys = 1;
        svr.prcopt.sateph = 0;
        svr.sol.rr = [-3961911.0, 3348999.0, 3698215.0, 0.0, 0.0, 0.0];
        svr.spp_x = [7.0; SPP_NX];
        let mut obs = mrtk_rtcm::msm::Obs {
            n: 1,
            ..Default::default()
        };
        obs.data[0].time = mrtk_core::time::Gtime {
            sec: 1796365217,
            frac: 0.0,
        };
        obs.data[0].sat = 1;
        obs.data[0].rcv = 1;
        obs.data[0].p[0] = 20_000_000.0;
        assert!(!svr.spp_seed(&obs));
        assert_eq!(svr.spp_x[..3], svr.sol.rr[..3]);
        assert!(
            svr.spp_x[3..].iter().all(|v| *v == 0.0),
            "clock and inter-system states restart at zero: {:?}",
            &svr.spp_x[..10]
        );
    }

    #[test]
    fn ppprtk_solution_position_copy_preserves_seed_velocity() {
        /* fidelity: upstream PPP-RTK copies only rr[0..3] from xa/x into
        sol->rr. The SPP/TDCP velocity in rr[3..6] survives for NMEA RMC. */
        let seed = [1.0, 2.0, 3.0, 0.12, -0.34, 0.56];
        let out = ppprtk_solution_rr_with_position(seed, &[9.0, 8.0, 7.0]);
        assert_eq!(out, [9.0, 8.0, 7.0, 0.12, -0.34, 0.56]);
    }

    #[test]
    fn ppprtk_correction_age_uses_freshest_clock_across_channels() {
        /* fidelity: upstream scans obs times against ssr_ch[ch][sat].t0[1]
        for every active channel and keeps the minimum age. */
        let mut obs = mrtk_rtcm::msm::Obs {
            n: 2,
            ..Default::default()
        };
        obs.data[0].time = mrtk_core::time::Gtime {
            sec: 1000,
            frac: 0.0,
        };
        obs.data[0].sat = 1;
        obs.data[1].time = mrtk_core::time::Gtime {
            sec: 1001,
            frac: 0.0,
        };
        obs.data[1].sat = 2;
        let mut ssr = vec![mrtk_nav::has::Ssr::default(); 2 * crate::svr::MAXSAT];
        ssr[0].t0[1].sec = 995;
        ssr[crate::svr::MAXSAT].t0[1].sec = 997;
        ssr[1].t0[1].sec = 990;
        assert_eq!(ppprtk_correction_age(&obs, &ssr, 1), 5.0);
        assert_eq!(ppprtk_correction_age(&obs, &ssr, 2), 3.0);
    }

    #[test]
    fn ppprtk_failed_solution_ns_requires_measurement_epilogue() {
        /* fidelity: upstream overwrites rtk->sol.ns only after a successful
        measurement-update epilogue. If lack-of-valid-satellites then rejects
        the epoch, that reduced count is still output; when zdres/filter never
        reached the epilogue, the SPP seed count survives. */
        assert_eq!(ppprtk_failed_solution_ns(13, None), 13);
        assert_eq!(ppprtk_failed_solution_ns(13, Some(2)), 2);
    }

    #[test]
    fn writesol_uses_upstream_nmea_primary_sentences_for_nmea_stream() {
        let mut svr = RtkSvr::new();
        svr.solopt[0].posf = 3;
        svr.sol = Sol {
            time: mrtk_core::time::Gtime {
                sec: 1749240018,
                frac: 0.0,
            },
            rr: [
                -3961911.0755610503,
                3348999.2628501812,
                3698215.0416781060,
                0.12,
                -0.34,
                0.56,
            ],
            stat: 6,
            ns: 14,
            age: 1.2,
            refid: 452,
            ..Sol::default()
        };
        svr.sbuf[0] = vec![0; 4096];
        svr.writesol();
        let n = svr.nsb[0] as usize;
        let out = String::from_utf8(svr.sbuf[0][..n].to_vec()).unwrap();
        assert_eq!(
            out,
            concat!(
                "$GNRMC,200000.00,A,3539.9789092,N,13947.5319072,E,1.29,0.00,060625,0.0,E,P,V*44\r\n",
                "$GNGGA,200000.00,3539.9789092,N,13947.5319072,E,3,14,1.0,30.822,M,37.540,M,1.2,0452*6D\r\n"
            )
        );
    }

    #[test]
    fn writesol_appends_extended_gsa_gsv_after_primary_nmea() {
        let mut svr = RtkSvr::new();
        svr.solopt[0].posf = 3;
        svr.prcopt.mode = PMODE_PPP_KINEMA;
        svr.sol = Sol {
            time: mrtk_core::time::Gtime {
                sec: 1749240018,
                frac: 0.0,
            },
            rr: [
                -3961911.0755610503,
                3348999.2628501812,
                3698215.0416781060,
                0.12,
                -0.34,
                0.56,
            ],
            stat: 6,
            ns: 14,
            age: 1.2,
            refid: 452,
            ..Sol::default()
        };
        let mut ppp = mrtk_ppp::ppp::Ppp::new(mrtk_ppp::ppp::PppOptions::default());
        for ssat in ppp.ssat.iter_mut() {
            ssat.vs = false;
        }
        /* G07 az 28.6 el 34.4 snr 45.6 dB-Hz — single-system sky keeps the GP
        talker and exercises the same field formatting as the direct oracle */
        ppp.ssat[6].vs = true;
        ppp.ssat[6].azel = [28.6f64.to_radians(), 34.4f64.to_radians()];
        ppp.ssat[6].snr[0] = 45600;
        svr.ppp_engine = Some(ppp);
        svr.sbuf[0] = vec![0; 8192];
        svr.writesol();
        let n = svr.nsb[0] as usize;
        let out = String::from_utf8(svr.sbuf[0][..n].to_vec()).unwrap();
        let primary_len = concat!(
            "$GNRMC,200000.00,A,3539.9789092,N,13947.5319072,E,1.29,0.00,060625,0.0,E,P,V*44\r\n",
            "$GNGGA,200000.00,3539.9789092,N,13947.5319072,E,3,14,1.0,30.822,M,37.540,M,1.2,0452*6D\r\n"
        )
        .len();
        assert!(out.starts_with(&out[..primary_len]));
        let ext = &out[primary_len..];
        assert!(
            ext.starts_with("$GPGSA,A,3,07,"),
            "single-system sky uses GP talker, got: {}",
            ext.lines().next().unwrap_or("")
        );
        assert!(
            ext.contains("$GPGSV,1,1,01,07,34,029,46"),
            "GSV carries az/el/snr formatting, got: {}",
            ext
        );
        /* negative extended interval suppresses the extended block entirely */
        let mut svr2 = RtkSvr::new();
        svr2.solopt[0].posf = 3;
        svr2.solopt[0].nmeaintv[1] = -1.0;
        svr2.prcopt.mode = PMODE_PPP_KINEMA;
        svr2.sol = svr.sol;
        let mut ppp2 = mrtk_ppp::ppp::Ppp::new(mrtk_ppp::ppp::PppOptions::default());
        for ssat in ppp2.ssat.iter_mut() {
            ssat.vs = false;
        }
        ppp2.ssat[6].vs = true;
        ppp2.ssat[6].azel = [28.6f64.to_radians(), 34.4f64.to_radians()];
        ppp2.ssat[6].snr[0] = 45600;
        svr2.ppp_engine = Some(ppp2);
        svr2.sbuf[0] = vec![0; 8192];
        svr2.writesol();
        let n2 = svr2.nsb[0] as usize;
        let out2 = String::from_utf8(svr2.sbuf[0][..n2].to_vec()).unwrap();
        assert!(!out2.contains("GSA"));
        assert!(!out2.contains("GSV"));
    }

    #[test]
    fn clas_current_channels_encode_upstream_nmea_refid() {
        let mut svr = RtkSvr::new();
        let mut ch0 = mrtk_clas::dispatch::ChannelState::default();
        ch0.current.in_use = true;
        ch0.current.l6prn = 195;
        ch0.current.facility = 2;
        let mut ch1 = mrtk_clas::dispatch::ChannelState::default();
        ch1.current.in_use = true;
        ch1.current.l6prn = 193;
        ch1.current.facility = 2;
        svr.clas = Some(vec![ch0, ch1]);
        assert_eq!(svr.current_clas_refid(1), 303);
        assert_eq!(svr.current_clas_refid(2), 313);
        svr.clas.as_mut().unwrap()[1].current.facility = 3;
        assert_eq!(svr.current_clas_refid(2), 319);
    }

    #[test]
    fn clas_samefac_uses_last_known_facility_when_current_is_missing() {
        /* upstream check_same_fac reads the last live facility for a channel whose
        failed current snapshot was cleared. A correction gap must not collapse
        into the zero-initialized default facility. */
        let mut svr = RtkSvr::new();
        let mut ch0 = mrtk_clas::dispatch::ChannelState::default();
        ch0.current.in_use = true;
        ch0.current.facility = 3;
        let mut ch1 = mrtk_clas::dispatch::ChannelState::default();
        ch1.current.in_use = true;
        ch1.current.facility = 3;
        svr.clas = Some(vec![ch0, ch1]);
        svr.check_clas_facility(2);
        assert!(svr.clas_same_facility());

        svr.clas.as_mut().unwrap()[1].current = mrtk_clas::corr::ClasCorr::default();
        assert!(
            svr.clas_same_facility(),
            "channel 1 still contributes last facility 3 while its current snapshot is absent"
        );

        svr.clas.as_mut().unwrap()[0].current.facility = 4;
        svr.check_clas_facility(2);
        assert!(
            !svr.clas_same_facility(),
            "live channel-0 facility 4 differs from channel 1's last facility 3"
        );
    }

    #[test]
    fn clas_facility_change_sets_filreset_and_missing_channel_keeps_memory() {
        let mut svr = RtkSvr::new();
        let mut ch0 = mrtk_clas::dispatch::ChannelState::default();
        ch0.current.in_use = true;
        ch0.current.facility = 3;
        let mut ch1 = mrtk_clas::dispatch::ChannelState::default();
        ch1.current.in_use = true;
        ch1.current.facility = 3;
        svr.clas = Some(vec![ch0, ch1]);

        svr.check_clas_facility(2);
        assert!(
            !svr.clas_filreset,
            "the first observed facility only initializes clas_lastfac"
        );
        svr.clas.as_mut().unwrap()[1].current.facility = 4;
        svr.check_clas_facility(2);
        assert!(svr.clas_filreset, "facility 3→4 schedules the filter reset");
        assert_eq!(svr.clas_lastfac, [3, 4]);

        svr.clas_filreset = false; // consumed by the next rover epoch
        svr.clas.as_mut().unwrap()[1].current = mrtk_clas::corr::ClasCorr::default();
        svr.check_clas_facility(2);
        assert!(
            !svr.clas_filreset,
            "a channel without current corrections neither changes nor clears the memory"
        );
        assert_eq!(svr.clas_lastfac, [3, 4]);
    }

    #[test]
    fn pending_clas_filreset_zeroes_nonposition_states_before_time_update() {
        let mut svr = RtkSvr::new();
        let mut engine = mrtk_ppprtk::engine::PppRtkEngine::new(1, false, 0);
        engine.x.fill(1.0);
        engine.tupd_gps_s = 100.0;
        engine.sol.stat = mrtk_ppprtk::engine::SOLQ_FIX;
        svr.ppprtk_engine = Some(engine);
        svr.clas_filreset = true;

        svr.consume_clas_filreset();
        let engine = svr.ppprtk_engine.as_ref().unwrap();
        assert_eq!(engine.x[..3], [1.0, 1.0, 1.0]);
        assert!(
            engine.x[3..].iter().all(|v| *v == 0.0),
            "static mode preserves position but resets iono/trop/bias states"
        );
        assert_eq!(engine.tupd_gps_s, 0.0);
        assert_eq!(engine.sol.stat, mrtk_ppprtk::engine::SOLQ_FLOAT);
        assert!(!svr.clas_filreset);
    }

    #[test]
    fn failed_correction_measurement_reset_preserves_position_and_honors_bridge() {
        let mut engine = mrtk_ppprtk::engine::PppRtkEngine::new(1, false, 0);
        engine.x.fill(1.0);
        engine.tupd_gps_s = 100.0;
        reset_failed_meas_states(&mut engine, false, true);
        assert!(
            engine.x.iter().all(|v| *v == 1.0),
            "a correction-gap bridge preserves the running filter"
        );
        assert_eq!(engine.tupd_gps_s, 100.0);

        reset_failed_meas_states(&mut engine, false, false);
        assert_eq!(engine.x[..3], [1.0, 1.0, 1.0]);
        assert!(
            engine.x[3..].iter().all(|v| *v == 0.0),
            "static startup failure resets non-position states"
        );
        assert_eq!(engine.tupd_gps_s, 0.0);

        engine.x.fill(1.0);
        engine.tupd_gps_s = 100.0;
        reset_failed_meas_states(&mut engine, true, false);
        assert!(
            engine.x.iter().all(|v| *v == 0.0),
            "dynamic startup failure resets the full state vector"
        );
        assert_eq!(engine.tupd_gps_s, 0.0);
    }

    #[test]
    fn failed_correction_measurement_writes_prereset_filter_position() {
        let mut engine = mrtk_ppprtk::engine::PppRtkEngine::new(1, false, 0);
        engine.x[..3].copy_from_slice(&[10.0, 20.0, 30.0]);
        let nx = engine.layout.nx();
        engine.p[0] = 1.0;
        engine.p[1] = 4.0;
        engine.p[2] = 6.0;
        engine.p[nx] = 4.0;
        engine.p[1 + nx] = 2.0;
        engine.p[1 + 2 * nx] = 5.0;
        engine.p[2 * nx] = 6.0;
        engine.p[2 + 2 * nx] = 3.0;
        let mut sol = Sol::default();
        sol.rr[..3].copy_from_slice(&[-1.0, -2.0, -3.0]);

        write_failed_meas_solution(&mut sol, &engine);

        assert_eq!(sol.rr[..3], [10.0, 20.0, 30.0]);
        assert_eq!(sol.qr, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn propagate_spp_ssat_ppprtk_copies_full_geometry_and_valid_single_bits() {
        /* fidelity: pntpos clears every ssat vs/azel, copies azimuth and
        elevation for every input row, but sets vs only for rows accepted by
        estpos/RAIM. PPP-RTK needs both angles for rtkoutstat $ION/$SAT. */
        let mut eng = mrtk_ppprtk::engine::PppRtkEngine::new_dyn(2, true, true, 0);
        for ss in &mut eng.ssat {
            ss.vs = true;
            ss.az = 9.0;
            ss.el = 9.0;
        }
        let obs = [
            mrtk_spp::spp::SppObs {
                sat: 1,
                ..Default::default()
            },
            mrtk_spp::spp::SppObs {
                sat: 2,
                ..Default::default()
            },
        ];
        let solution = mrtk_spp::spp::SppSolution {
            azels: vec![[0.1, 0.2], [0.3, 0.4]],
            vsat: vec![true, false],
            resp: vec![0.0, 0.0],
            time: mrtk_core::time::Gtime::default(),
            rr: [0.0; 3],
            dtr: [0.0; mrtk_spp::spp::NT],
            xclk: [0.0; mrtk_spp::spp::NT],
            qr: [0.0; 6],
            ns: 1,
            dops: [0.0; 4],
            vel: [0.0; 3],
            qv: [0.0; 6],
            converged: true,
            rejected: false,
        };
        propagate_spp_ssat_ppprtk(&mut eng, &obs, &solution);
        assert!(eng.ssat[0].vs);
        assert_eq!((eng.ssat[0].az, eng.ssat[0].el), (0.1, 0.2));
        assert!(!eng.ssat[1].vs);
        assert_eq!((eng.ssat[1].az, eng.ssat[1].el), (0.3, 0.4));
        assert!(!eng.ssat[2].vs);
        assert_eq!((eng.ssat[2].az, eng.ssat[2].el), (0.0, 0.0));
    }

    #[test]
    fn propagate_spp_ssat_copies_geometry_and_valid_single_bits() {
        /* fidelity: pntpos clears every ssat vs/azel, copies azel for every
        input row, but sets vs only for rows accepted by estpos/RAIM. */
        let mut ppp = mrtk_ppp::ppp::Ppp::new(mrtk_ppp::ppp::PppOptions::default());
        for ss in &mut ppp.ssat {
            ss.azel_el = 1.0;
            ss.vs = true;
        }
        let obs = [
            mrtk_spp::spp::SppObs {
                sat: 1,
                ..Default::default()
            },
            mrtk_spp::spp::SppObs {
                sat: 2,
                ..Default::default()
            },
        ];
        let solution = mrtk_spp::spp::SppSolution {
            azels: vec![[0.1, 0.2], [0.3, 0.4]],
            vsat: vec![true, false],
            resp: vec![0.0, 0.0],
            time: mrtk_core::time::Gtime::default(),
            rr: [0.0; 3],
            dtr: [0.0; mrtk_spp::spp::NT],
            xclk: [0.0; mrtk_spp::spp::NT],
            qr: [0.0; 6],
            ns: 1,
            dops: [0.0; 4],
            vel: [0.0; 3],
            qv: [0.0; 6],
            converged: true,
            rejected: false,
        };
        propagate_spp_ssat(&mut ppp, &obs, &solution);
        assert!(ppp.ssat[0].vs);
        assert_eq!(ppp.ssat[0].azel_el, 0.2);
        assert!(!ppp.ssat[1].vs);
        assert_eq!(ppp.ssat[1].azel_el, 0.4);
        assert!(!ppp.ssat[2].vs);
        assert_eq!(ppp.ssat[2].azel_el, 0.0);
    }

    #[test]
    fn correction_gap_restores_outc_only_for_present_carriers() {
        let mut engine = mrtk_ppprtk::engine::PppRtkEngine::new(2, false, 0);
        engine.ssat[0].outc[0] = 4;
        engine.ssat[0].outc[1] = 5;
        engine.ssat[1].outc[0] = 6;
        let outc0: Vec<Vec<u32>> = engine
            .ssat
            .iter()
            .map(|ss| ss.outc.iter().map(|_| 1).collect())
            .collect();
        let mut obs = mrtk_ppprtk::meas::MeasObs {
            sat: 1,
            ..Default::default()
        };
        obs.l[0] = 100.0;
        restore_outc_gap(&mut engine, &[obs], &outc0, 2);
        assert_eq!(engine.ssat[0].outc[0], 1);
        assert_eq!(engine.ssat[0].outc[1], 5);
        assert_eq!(engine.ssat[1].outc[0], 6);
    }

    #[test]
    fn spp_options_enable_cn0_weighting_only_for_clas_enhanced_seed() {
        let mut prc = PrcOpt::default();
        prc.mode = PMODE_PPP_RTK;
        prc.enhanced_spp_seed = 1;
        let opt = spp_solver_options(&prc);
        assert_eq!((opt.err[5], opt.err[6]), (50.0, 0.5));
        assert!(opt.use_iflc && opt.trop_saas && !opt.iono_brdc);
        assert!(opt.tdcp);
        assert_eq!((opt.tdcpjump, opt.thresdop), (5.0, 1.0));
        assert_eq!((opt.rejethres, opt.rejeminsat), (20.0, 7));
        assert!(!opt.raim_fde && !opt.ign_chierr);
        assert_eq!((opt.robust, opt.robustk), (0, [0.0, 0.0]));

        prc.posopt[4] = 1;
        prc.maxgdop = 17.0;
        prc.ign_chierr = 1;
        prc.robust = 1;
        prc.robustk = [2.0, 5.0];
        let opt = spp_solver_options(&prc);
        assert!(opt.raim_fde && opt.ign_chierr);
        assert_eq!(opt.maxgdop, 17.0);
        assert_eq!((opt.robust, opt.robustk), (1, [2.0, 5.0]));

        prc.enhanced_spp_seed = 2;
        let opt = spp_solver_options(&prc);
        assert_eq!((opt.robust, opt.robustk), (1, [1.5, 4.0]));

        prc.posopt[4] = 0;
        prc.maxgdop = 30.0;
        prc.ign_chierr = 0;
        prc.robust = 0;
        prc.robustk = [0.0, 0.0];
        prc.enhanced_spp_seed = 0;
        let opt = spp_solver_options(&prc);
        assert_eq!((opt.err[5], opt.err[6]), (0.0, 0.0));
        assert!(!opt.tdcp);
        assert_eq!((opt.rejethres, opt.rejeminsat), (20.0, 7));

        prc.enhanced_spp_seed = 1;
        prc.mode = PMODE_SINGLE;
        let opt = spp_solver_options(&prc);
        assert_eq!((opt.err[5], opt.err[6]), (0.0, 0.0));
        assert!(!opt.tdcp);
        assert_eq!(opt.rejethres, 0.0);
    }

    #[test]
    fn spp_options_follow_realtime_qzss_signal_plan_frequency() {
        let mut prc = PrcOpt::default();
        prc.mode = PMODE_PPP_RTK;
        prc.sigplan = mrtk_io::sigplan::SigPlan::default_layout();
        mrtk_io::sigplan::apply_claslib_ppprtk_obsdef(&mut prc.sigplan);
        let opt = spp_solver_options(&prc);
        assert!((opt.freq2_qzs - 1.22760e9).abs() < 1.0, "{}", opt.freq2_qzs);
    }

    #[test]
    fn clas_discnt_change_reinitializes_phase_bias_and_marks_slip() {
        let mut svr = RtkSvr::new();
        svr.prcopt.minlock = 5;
        svr.prcopt.std[0] = 100.0;
        svr.ppprtk_engine = Some(mrtk_ppprtk::engine::PppRtkEngine::new(1, false, 0));

        let mut ch0 = mrtk_clas::dispatch::ChannelState::default();
        ch0.current.smode[0][0] = 1;
        svr.clas = Some(vec![ch0, mrtk_clas::dispatch::ChannelState::default()]);
        svr.nav_ssr_ch[0].t0[5].sec = 1;
        svr.nav_ssr_ch[0].pbias[0] = 0.1;
        svr.nav_ssr_ch[0].discnt[0] = (1 | 0x04) << 4;

        let mut meas = mrtk_ppprtk::meas::MeasObs {
            sat: 1,
            ..Default::default()
        };
        meas.code[0] = 1;
        meas.l[0] = 1000.0;
        meas.p[0] = 100.0;
        let obs = [meas];
        let ib = {
            let engine = svr.ppprtk_engine.as_ref().unwrap();
            engine.layout.ib(1, 0)
        };
        svr.detect_clas_phase_discontinuity(&obs, 1, 1);
        assert_eq!(
            svr.ppprtk_engine.as_ref().unwrap().x[ib],
            0.0,
            "the first valid discontinuity counter only initializes memory"
        );

        svr.nav_ssr_ch[0].discnt[0] = (2 | 0x04) << 4;
        svr.detect_clas_phase_discontinuity(&obs, 1, 1);
        let engine = svr.ppprtk_engine.as_ref().unwrap();
        assert_ne!(
            engine.x[ib], 0.0,
            "changed counter must reset the phase bias"
        );
        assert_eq!(engine.ssat[0].lock[0], -5);
        assert!(engine.ssat[0].pbreset[0]);
        assert_eq!(engine.ssat[0].slip[0] & 1, 1);
    }

    #[test]
    fn clas_discnt_memory_is_persistent_per_channel() {
        let mut svr = RtkSvr::new();
        svr.prcopt.minlock = 5;
        svr.ppprtk_engine = Some(mrtk_ppprtk::engine::PppRtkEngine::new(1, false, 0));

        let mut ch0 = mrtk_clas::dispatch::ChannelState::default();
        ch0.current.smode[0][0] = 1;
        let mut ch1 = mrtk_clas::dispatch::ChannelState::default();
        ch1.current.smode[0][0] = 1;
        svr.clas = Some(vec![ch0, ch1]);
        for ch in 0..2 {
            let si = ch * crate::svr::MAXSAT;
            svr.nav_ssr_ch[si].t0[5].sec = 1;
            svr.nav_ssr_ch[si].pbias[0] = 0.1;
            svr.nav_ssr_ch[si].discnt[0] = (1 | 0x04) << 4;
        }

        let mut meas = mrtk_ppprtk::meas::MeasObs {
            sat: 1,
            ..Default::default()
        };
        meas.code[0] = 1;
        meas.l[0] = 1000.0;
        meas.p[0] = 100.0;
        let obs = [meas];
        svr.detect_clas_phase_discontinuity(&obs, 2, 1);
        assert!(!svr.ppprtk_engine.as_ref().unwrap().ssat[0].pbreset[0]);

        svr.nav_ssr_ch[crate::svr::MAXSAT].discnt[0] = (2 | 0x04) << 4;
        svr.detect_clas_phase_discontinuity(&obs, 2, 1);
        assert!(svr.ppprtk_engine.as_ref().unwrap().ssat[0].pbreset[0]);

        {
            let engine = svr.ppprtk_engine.as_mut().unwrap();
            engine.ssat[0].pbreset[0] = false;
            engine.x[engine.layout.ib(1, 0)] = 0.0;
        }
        svr.detect_clas_phase_discontinuity(&obs, 2, 1);
        assert!(
            !svr.ppprtk_engine.as_ref().unwrap().ssat[0].pbreset[0],
            "an unchanged per-channel counter must not reset again"
        );

        svr.nav_ssr_ch[0].discnt[0] = (2 | 0x04) << 4;
        svr.detect_clas_phase_discontinuity(&obs, 2, 1);
        assert!(
            svr.ppprtk_engine.as_ref().unwrap().ssat[0].pbreset[0],
            "channel-local memory must notice a later ch0 transition independently"
        );
    }

    #[test]
    fn clas_discnt_without_measurement_clears_bias_without_pbreset() {
        let mut svr = RtkSvr::new();
        svr.prcopt.minlock = 7;
        svr.ppprtk_engine = Some(mrtk_ppprtk::engine::PppRtkEngine::new(1, false, 0));

        let mut ch0 = mrtk_clas::dispatch::ChannelState::default();
        ch0.current.smode[0][0] = 1;
        svr.clas = Some(vec![ch0, mrtk_clas::dispatch::ChannelState::default()]);
        svr.nav_ssr_ch[0].t0[5].sec = 1;
        svr.nav_ssr_ch[0].pbias[0] = 0.1;
        svr.nav_ssr_ch[0].discnt[0] = (1 | 0x04) << 4;

        let mut meas = mrtk_ppprtk::meas::MeasObs {
            sat: 1,
            ..Default::default()
        };
        meas.code[0] = 1;
        meas.p[0] = 100.0;
        let obs = [meas];
        svr.detect_clas_phase_discontinuity(&obs, 1, 1);
        svr.nav_ssr_ch[0].discnt[0] = (2 | 0x04) << 4;
        svr.detect_clas_phase_discontinuity(&obs, 1, 1);

        let engine = svr.ppprtk_engine.as_ref().unwrap();
        let ib = engine.layout.ib(1, 0);
        assert_eq!(engine.x[ib], 0.0);
        assert_eq!(engine.ssat[0].lock[0], -7);
        assert!(!engine.ssat[0].pbreset[0]);
        assert_eq!(engine.ssat[0].slip[0] & 1, 1);
    }

    #[test]
    fn ppprtk_output_epilogue_requires_engine_epilogue() {
        let mut eng = mrtk_ppprtk::engine::PppRtkEngine::new_dyn(2, false, false, 0);
        eng.ssat[0].fix[0] = 2;
        eng.ssat[0].slip[0] = 1;
        let obs = Obs::default();
        save_ppprtk_output_epilogue_if_reached(&mut eng, &obs, 2);
        assert_eq!(eng.ssat[0].fix[0], 2);
        assert_eq!(eng.ssat[0].slipc[0], 0);
    }

    #[test]
    fn ppprtk_epilogue_degrades_hold_flags_and_latches_epoch_slip() {
        let mut eng = mrtk_ppprtk::engine::PppRtkEngine::new_dyn(2, false, false, 0);
        eng.ssat[0].fix[0] = 2;
        eng.ssat[0].fix[1] = 3;
        eng.ssat[0].slip[0] = 1;
        eng.ssat[0].slip[1] = 2;
        update_ppprtk_fix_slip_epilogue(&mut eng, mrtk_ppprtk::engine::SOLQ_FLOAT, 2);
        assert_eq!(eng.ssat[0].fix[0], 1);
        assert_eq!(eng.ssat[0].fix[1], 3);
        assert_eq!(eng.ssat[0].slipc[0], 1);
        assert_eq!(eng.ssat[0].slipc[1], 0);
        eng.ssat[0].fix[0] = 2;
        update_ppprtk_fix_slip_epilogue(&mut eng, mrtk_ppprtk::engine::SOLQ_FIX, 2);
        assert_eq!(eng.ssat[0].fix[0], 2);
    }
}
