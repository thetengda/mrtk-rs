//! post-processing CLAS PPP-RTK driver.
//!
//! fidelity target: the PMODE_PPP_RTK branch of upstream postpos/rtkpos. The
//! correction scheduler is post-specific (`PostClasRuntime`); measurement
//! assembly and the persistent filter are shared with the realtime lane.

use crate::claspost::PostClasRuntime;
use crate::postpos::{
    input_navsys_allows, post_spp_second_slot, screent_input, unpack_obscode, Inputs,
    PostStatWriter,
};
use crate::sol::Sol;
use mrtk_core::coord::ecef2pos;
use mrtk_core::time::Gtime;
use mrtk_opt::{FilOpt, PrcOpt};
use mrtk_spp::spp::{pntpos_with_init_tdcp, SppOptions, SppPrevSolution, SppTdcpState, NX};

const CLIGHT: f64 = 299_792_458.0;
const SOLQ_NONE: i32 = 0;
const SOLQ_SINGLE: i32 = 5;
const IONOOPT_IFLC: i32 = 3;

fn unix_time(time: Gtime) -> f64 {
    time.sec as f64 + time.frac
}

fn ppprtk_spp_obs(
    rows: &[&mrtk_io::rinex_obs::Obs],
    nav: &mrtk_nav::eph::Nav,
    pop: &PrcOpt,
) -> Vec<mrtk_spp::spp::SppObs> {
    rows.iter()
        .filter_map(|o| {
            mrtk_io::sig::satno2sysprn(o.sat).map(|(sys, _)| {
                let second = post_spp_second_slot(o, sys, pop.nf > 1, pop.correction, nav);
                mrtk_spp::spp::SppObs {
                    time: o.time,
                    sat: o.sat,
                    sys,
                    p: o.p[0],
                    code: unpack_obscode(o.code[0]),
                    code2: unpack_obscode(o.code[second]),
                    p2: o.p[second],
                    snr: o.snr[0],
                    snr2: o.snr[second],
                    freq2_idx: second,
                    l: o.l[0],
                    d: o.d[0],
                    lli: o.lli[0],
                }
            })
        })
        .collect()
}

fn spp_options(pop: &PrcOpt) -> SppOptions {
    let seed_iflc = pop.nf > 1;
    let mut opt = SppOptions {
        elmin: pop.elmin,
        iono_brdc: !seed_iflc,
        trop_saas: true,
        use_iflc: seed_iflc,
        iono_off_error: pop.ionoopt == 0,
        trop_off_error: pop.tropopt == 0,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
            mask: pop.snrmask.mask,
        },
        ..Default::default()
    };
    opt.err.copy_from_slice(&pop.err);
    let qzs_fnum =
        mrtk_io::sigplan::freq_idx2freq_num(mrtk_io::sigplan::SYS_QZS, 1, Some(&pop.sigplan));
    if qzs_fnum > 0 {
        opt.freq2_qzs = mrtk_io::sigplan::freq_num2freq(
            mrtk_io::sigplan::SYS_QZS,
            qzs_fnum,
            0,
            Some(&pop.sigplan),
        );
    }
    /* fidelity: the 20 m/7-satellite SPP seed auto-default is private to
    PPP-RTK/VRS. SSR2OSR uses the ordinary configured threshold (zero means
    off), even though its correction conversion consumes the same seed. */
    let clas_seed_defaults = pop.mode == 9 || pop.mode == 12;
    opt.rejethres = if pop.rejethres == 0.0 && clas_seed_defaults {
        20.0
    } else {
        pop.rejethres
    };
    opt.rejeminsat = if pop.rejeminsat == 0 && clas_seed_defaults {
        7
    } else {
        pop.rejeminsat.max(0) as usize
    };
    opt.raim_fde = pop.posopt[4] != 0;
    opt.maxgdop = pop.maxgdop;
    opt.ign_chierr = pop.ign_chierr != 0;
    opt.robust = pop.robust;
    opt.robustk = pop.robustk;
    if clas_seed_defaults && pop.enhanced_spp_seed >= 1 {
        opt.err[5] = 50.0;
        opt.err[6] = 0.5;
        opt.tdcp = true;
        opt.tdcpjump = 5.0;
        opt.thresdop = 1.0;
        if pop.enhanced_spp_seed == 2 {
            opt.robust = 1;
            opt.robustk = [1.5, 4.0];
        }
    }
    opt
}

struct SeedState {
    x: [f64; NX],
    tdcp: SppTdcpState,
    sol: Sol,
}

impl Default for SeedState {
    fn default() -> Self {
        Self {
            x: [0.0; NX],
            tdcp: SppTdcpState::default(),
            sol: Sol::default(),
        }
    }
}

fn spp_seed(
    state: &mut SeedState,
    epobs: &[&mrtk_io::rinex_obs::Obs],
    nav: &mrtk_nav::eph::Nav,
    pop: &PrcOpt,
    ssr_ch: Option<&[mrtk_nav::has::Ssr]>,
) -> (bool, Option<mrtk_spp::spp::SppSolution>) {
    let spobs = ppprtk_spp_obs(epobs, nav, pop);
    if spobs.is_empty() {
        state.sol = Sol::default();
        return (false, None);
    }
    let opt = spp_options(pop);
    state.x[..3].copy_from_slice(&state.sol.rr[..3]);
    state.x[3..].fill(0.0);
    let prev = SppPrevSolution {
        time: state.sol.time,
        rr: [state.sol.rr[0], state.sol.rr[1], state.sol.rr[2]],
        valid: state.sol.time.sec != 0
            && (state.sol.rr[0].powi(2) + state.sol.rr[1].powi(2) + state.sol.rr[2].powi(2)).sqrt()
                > 0.0,
    };
    let ssrapc_sd = if !opt.tdcp && pop.sateph == 3 {
        ssr_ch.map(|ssr| ssrapc_satposs(&spobs, nav, ssr))
    } else {
        None
    };
    let solution = if opt.tdcp {
        pntpos_with_init_tdcp(
            &spobs,
            nav,
            &opt,
            &nav.ion_gps,
            &mut state.x,
            &mut state.tdcp,
            &prev,
        )
    } else if let Some(sd) = ssrapc_sd.as_deref() {
        mrtk_spp::spp::pntpos_ext(&spobs, sd, nav, &opt, &nav.ion_gps, &mut state.x)
    } else {
        mrtk_spp::spp::pntpos_with_init(&spobs, nav, &opt, &nav.ion_gps, &mut state.x)
    };
    let Some(solution) = solution else {
        state.sol.time = epobs[0].time;
        state.sol.stat = SOLQ_NONE;
        return (false, None);
    };
    state.sol = Sol {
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
    let rejected = solution.rejected;
    (!rejected, Some(solution))
}

/// transmission-time satellite positions with CLAS/L6 SSR APC corrections.
/// fidelity: upstream satposs(EPHOPT_SSRAPC): broadcast-clock transmission
/// iteration, iode-matched broadcast ephemeris, midpointed SSR validity window,
/// radial/along/cross correction application and SSR clock correction. This is
/// needed by SSR2OSR because unlike PPP-RTK/VRS its SPP seed deliberately uses
/// brdc+ssrapc rather than a broadcast-only private copy.
fn ssrapc_satposs(
    obs: &[mrtk_spp::spp::SppObs],
    nav: &mrtk_nav::eph::Nav,
    ssr_ch: &[mrtk_nav::has::Ssr],
) -> Vec<mrtk_spp::spp::SatData> {
    const MAXAGESSR: f64 = 60.0;
    const MAXECORSSR: f64 = 10.0;
    const MAXCCORSSR: f64 = 1e-6 * CLIGHT;

    fn var_urassr(ura: i32) -> f64 {
        if ura <= 0 {
            return 0.15 * 0.15;
        }
        if ura >= 63 {
            return 5.4665 * 5.4665;
        }
        let std = (3.0f64.powi((ura >> 3) & 7) * (1.0 + (ura & 7) as f64 / 4.0) - 1.0) * 1e-3;
        std * std
    }

    fn cross(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    obs.iter()
        .map(|o| {
            let mut out = mrtk_spp::spp::SatData {
                rs: [0.0; 3],
                rsv: [0.0; 3],
                dts: 0.0,
                ddts: 0.0,
                var: 0.0,
                ok: false,
            };
            let pr = if o.p != 0.0 { o.p } else { o.p2 };
            if pr == 0.0 || !(1..=mrtk_clas::ssr::MAXSAT as i32).contains(&o.sat) {
                return out;
            }
            let ssr = &ssr_ch[(o.sat - 1) as usize];
            if ssr.t0[0].sec == 0 && ssr.t0[0].frac == 0.0 {
                return out;
            }
            if ssr.t0[1].sec == 0 && ssr.t0[1].frac == 0.0 {
                return out;
            }
            if ssr.iod[0] != ssr.iod[1] {
                return out;
            }
            let Some(eph0) = nav.eph_for(o.sat, o.time) else {
                return out;
            };
            let tt0 = o.time.timeadd(-pr / CLIGHT);
            let Some(dt0) = mrtk_nav::ephclk::ephclk_with(tt0, eph0) else {
                return out;
            };
            let tt = tt0.timeadd(-dt0);
            let mut t1 = tt.timediff(&ssr.t0[0]);
            let mut t2 = tt.timediff(&ssr.t0[1]);
            if t1.abs() > MAXAGESSR || t2.abs() > MAXAGESSR {
                return out;
            }
            if ssr.udi[0] >= 1.0 {
                t1 -= ssr.udi[0] / 2.0;
            }
            if ssr.udi[1] >= 1.0 {
                t2 -= ssr.udi[1] / 2.0;
            }
            let mut deph = [0.0; 3];
            for i in 0..3 {
                deph[i] = ssr.deph[i] + ssr.ddeph[i] * t1;
            }
            let mut dclk = ssr.dclk[0] + ssr.dclk[1] * t2 + ssr.dclk[2] * t2 * t2;
            let t3 = tt.timediff(&ssr.t0[2]);
            if ssr.iod[0] == ssr.iod[2]
                && (ssr.t0[2].sec != 0 || ssr.t0[2].frac != 0.0)
                && t3.abs() < 10.0
            {
                dclk += ssr.hrclk;
            }
            let enorm = deph.iter().map(|v| v * v).sum::<f64>().sqrt();
            if enorm > MAXECORSSR || dclk.abs() > MAXCCORSSR {
                return out;
            }
            let Some(eph) = nav.seleph(o.time, o.sat, ssr.iode) else {
                return out;
            };
            let sp0 = mrtk_nav::satpos::satpos_eph(tt, eph);
            if sp0.rs == [0.0; 3] {
                return out;
            }
            let sp1 = mrtk_nav::satpos::satpos_eph(tt.timeadd(1e-3), eph);
            if sp1.rs == [0.0; 3] {
                return out;
            }
            let mut rsv = [0.0; 3];
            for i in 0..3 {
                rsv[i] = (sp1.rs[i] - sp0.rs[i]) / 1e-3;
            }
            let vn = rsv.iter().map(|v| v * v).sum::<f64>().sqrt();
            if vn == 0.0 {
                return out;
            }
            let ea = [rsv[0] / vn, rsv[1] / vn, rsv[2] / vn];
            let rc = cross(&sp0.rs, &rsv);
            let rn = rc.iter().map(|v| v * v).sum::<f64>().sqrt();
            if rn == 0.0 {
                return out;
            }
            let ec = [rc[0] / rn, rc[1] / rn, rc[2] / rn];
            let er = cross(&ea, &ec);
            let mut rs = sp0.rs;
            for i in 0..3 {
                rs[i] += -(er[i] * deph[0] + ea[i] * deph[1] + ec[i] * deph[2]);
            }
            let tk = tt.timediff(&eph.toc);
            let mut brdc_dts = eph.f0 + eph.f1 * tk + eph.f2 * tk * tk;
            let rv = sp0.rs[0] * rsv[0] + sp0.rs[1] * rsv[1] + sp0.rs[2] * rsv[2];
            brdc_dts -= 2.0 * rv / CLIGHT / CLIGHT;
            out.rs = rs;
            out.rsv = rsv;
            out.dts = brdc_dts + dclk / CLIGHT;
            out.ddts = eph.f1 + 2.0 * eph.f2 * tk;
            out.var = var_urassr(ssr.ura);
            out.ok = true;
            out
        })
        .collect()
}

fn propagate_spp_ssat(
    eng: &mut mrtk_ppprtk::engine::PppRtkEngine,
    spobs: &[mrtk_spp::spp::SppObs],
    solution: &mrtk_spp::spp::SppSolution,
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

fn update_fix_slip_epilogue(eng: &mut mrtk_ppprtk::engine::PppRtkEngine, stat: i32, nf: usize) {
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

fn save_snr_epilogue(
    eng: &mut mrtk_ppprtk::engine::PppRtkEngine,
    meas_obs: &[mrtk_ppprtk::meas::MeasObs],
    nf: usize,
) {
    for o in meas_obs {
        if !(1..=mrtk_ppprtk::state::MAXSAT as i32).contains(&o.sat) {
            continue;
        }
        let ssat = &mut eng.ssat[(o.sat - 1) as usize];
        for f in 0..nf.min(ssat.snr.len()) {
            ssat.snr[f] = (o.snr.get(f).copied().unwrap_or(0.0) * 1000.0).round() as u16;
        }
    }
}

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

fn consume_clas_filreset(
    engine: &mut mrtk_ppprtk::engine::PppRtkEngine,
    filreset: &mut bool,
    dynamics: bool,
) {
    if !*filreset {
        return;
    }
    if dynamics {
        engine.x.fill(0.0);
    } else {
        for v in engine.x.iter_mut().skip(engine.layout.np) {
            *v = 0.0;
        }
    }
    engine.sol.stat = mrtk_ppprtk::engine::SOLQ_FLOAT;
    engine.tupd_gps_s = 0.0;
    *filreset = false;
}

fn check_clas_facility(
    channels: &[mrtk_clas::dispatch::ChannelState],
    lastfac: &mut [i32; 2],
    filreset: &mut bool,
    nch: usize,
) {
    for ch in 0..nch.min(2).min(channels.len()) {
        if !channels[ch].current.in_use {
            continue;
        }
        let facility = channels[ch].current.facility;
        if lastfac[ch] != facility {
            if lastfac[ch] != -1 {
                *filreset = true;
            }
            lastfac[ch] = facility;
        }
    }
}

fn clas_same_facility(channels: &[mrtk_clas::dispatch::ChannelState], lastfac: &[i32; 2]) -> bool {
    let mut fac = [0; 2];
    for ch in 0..2 {
        let current = channels
            .get(ch)
            .map(|c| (c.current.in_use, c.current.facility))
            .unwrap_or((false, 0));
        fac[ch] = if current.0 || lastfac[ch] < 0 {
            current.1
        } else {
            lastfac[ch]
        };
    }
    fac[0] == fac[1]
}

fn detect_clas_phase_discontinuity(
    engine: &mut mrtk_ppprtk::engine::PppRtkEngine,
    channels: &[mrtk_clas::dispatch::ChannelState],
    nav_ssr_ch: &[mrtk_nav::has::Ssr],
    meas_obs: &[mrtk_ppprtk::meas::MeasObs],
    pop: &PrcOpt,
    nch: usize,
    nf: usize,
) {
    use mrtk_io::sig::satno2sysprn;
    use mrtk_nav::satpos::NavSys;
    let nf = nf.min(3);
    let plan = pop.sigplan;
    let mut obsf = vec![Vec::new(); nf];
    for f in 0..nf {
        for o in meas_obs.iter().take(128) {
            let lam = satno2sysprn(o.sat)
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

    for o in meas_obs.iter().take(128) {
        if !(1..=mrtk_clas::ssr::MAXSAT as i32).contains(&o.sat) {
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
                let ssr = &nav_ssr_ch[ch * mrtk_clas::ssr::MAXSAT + isat];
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
                    if pop.std[0] > 0.0 { pop.std[0] } else { 100.0 },
                    pop.minlock,
                    &mut locks,
                    &mut pbreset,
                );
                for (ss, (&lock, &pbreset_flag)) in
                    engine.ssat.iter_mut().zip(locks.iter().zip(pbreset.iter()))
                {
                    if f < ss.lock.len() {
                        ss.lock[f] = lock;
                    }
                    if f < ss.pbreset.len() {
                        ss.pbreset[f] = pbreset_flag;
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
                    engine.ssat[isat].lock[f] = -pop.minlock;
                }
            }
            if isat < engine.ssat.len() && f < engine.ssat[isat].slip.len() {
                engine.ssat[isat].slip[f] |= 1;
            }
        }
    }
}

fn clas_nmea_refid(channels: &[mrtk_clas::dispatch::ChannelState], nch: usize) -> i32 {
    let mut fac = -1;
    let mut id = 0;
    for ch in 0..nch.min(2).min(channels.len()) {
        let corr = &channels[ch].current;
        if !corr.in_use {
            continue;
        }
        let digit = corr.l6prn - 192;
        if (1..=7).contains(&digit) {
            id += digit * if ch == 0 { 100 } else { 10 };
        }
        if corr.facility >= 0 {
            fac = if fac < 0 || fac == corr.facility + 1 {
                corr.facility + 1
            } else {
                9
            };
        }
    }
    if id != 0 {
        id + if fac < 0 { 0 } else { fac }
    } else {
        0
    }
}

fn correction_age(
    time: Gtime,
    meas_obs: &[mrtk_ppprtk::meas::MeasObs],
    nav_ssr_ch: &[mrtk_nav::has::Ssr],
    nch: usize,
) -> f64 {
    let mut age = 1e4f64;
    for ch in 0..nch {
        for d in meas_obs {
            if !(1..=mrtk_clas::ssr::MAXSAT as i32).contains(&d.sat) {
                continue;
            }
            let si = (d.sat - 1) as usize;
            if let Some(ssr) = nav_ssr_ch.get(ch * mrtk_clas::ssr::MAXSAT + si) {
                let sat_age = time.timediff(&ssr.t0[1]) as f32 as f64;
                if age > sat_age {
                    age = sat_age;
                }
            }
        }
    }
    age
}

fn load_resources(
    fopt: &FilOpt,
    pop: &PrcOpt,
) -> (
    Option<mrtk_clas::griddef::GridPos>,
    Vec<mrtk_clas::oload::ClasOload>,
    Option<mrtk_clas::isb::IsbTable>,
    Option<mrtk_clas::isb::L2cShiftTable>,
) {
    let grid = std::fs::read_to_string(&fopt.grid)
        .ok()
        .and_then(|text| mrtk_clas::griddef::read_grid_def(&text));
    let oloads = if pop.tidecorr == 3 && !fopt.blq.is_empty() {
        std::fs::read_to_string(&fopt.blq)
            .ok()
            .and_then(|text| mrtk_clas::oload::read_blq_grid(&text))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let isb = if pop.isb == 1 && !fopt.isb.is_empty() {
        std::fs::read_to_string(&fopt.isb)
            .ok()
            .map(|text| mrtk_clas::isb::IsbTable::parse(&text, &pop.rectype[0]))
    } else {
        None
    };
    let l2c = if pop.phasshft == 1 && !fopt.phacyc.is_empty() {
        std::fs::read_to_string(&fopt.phacyc)
            .ok()
            .and_then(|text| mrtk_clas::isb::L2cShiftTable::parse(&text).ok())
    } else {
        None
    };
    (grid, oloads, isb, l2c)
}

/// Run the persistent post PPP-RTK filter over rover epochs. This is the first
/// production dispatch slice: correction scheduling/retrieval, measurement
/// assembly, single/merged-channel filtering and detailed `.stat` emission are
/// upstream-shaped; their remaining numeric residuals are separately documented.
pub(crate) fn procpos_ppprtk(
    inputs: &Inputs,
    ts: Gtime,
    te: Gtime,
    tint: f64,
    pop: &PrcOpt,
    fopt: &FilOpt,
    mut statout: Option<&mut PostStatWriter>,
) -> Vec<Sol> {
    use mrtk_ppprtk::engine::{
        ppp_rtk_epoch_after_time_update, ppp_rtk_epoch_multi_after_time_update,
        ppp_rtk_time_update, EpochInput, MergeEpochInput, PppRtkEngine,
    };
    use std::collections::BTreeMap;

    let (grid, oloads, isb, l2c) = load_resources(fopt, pop);
    let Some(grid_pos) = grid else {
        return Vec::new();
    };
    let mut runtime = PostClasRuntime::new(inputs.clas_plan.clone(), grid_pos);
    let mut engine = PppRtkEngine::new_dyn(
        pop.nf.max(1) as usize,
        pop.dynamics != 0,
        true,
        if pop.tropopt == 3 {
            1
        } else if pop.tropopt == 4 {
            2
        } else {
            0
        },
    );
    let mut meas_asm = mrtk_ppprtk::meas::MeasAssembler::default();
    meas_asm.snrmask = mrtk_core::misc::SnrMask {
        ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
        mask: pop.snrmask.mask,
    };
    meas_asm.l2c_shift_cycles = if pop.phasshft == 1 {
        l2c.as_ref().map(|t| t.bias(&pop.rectype[0])).unwrap_or(0.0)
    } else {
        0.0
    };
    let empty_erp = mrtk_io::erp::Erp::default();
    let erp = inputs.erp.as_ref().unwrap_or(&empty_erp);
    let mut seed = SeedState::default();
    let mut treset = Gtime::default();
    let mut clas_lastfac = [-1; 2];
    let mut clas_filreset = false;

    let mut epochs: BTreeMap<(i64, i64), Vec<&mrtk_io::rinex_obs::Obs>> = BTreeMap::new();
    for o in inputs.obs.iter().filter(|o| {
        o.rcv == 1
            && screent_input(o.time, ts, te, tint)
            && mrtk_io::sig::satno2sysprn(o.sat)
                .map(|(sys, _)| input_navsys_allows(sys, o.sat, pop.navsys as u32))
                .unwrap_or(false)
    }) {
        epochs
            .entry((o.time.sec, (o.time.frac * 1e6) as i64))
            .or_default()
            .push(o);
    }
    let mut epoch_rows: Vec<_> = epochs.into_values().collect();
    if pop.soltype == 1 {
        epoch_rows.reverse();
    }
    let nf = pop.nf.clamp(1, 3) as usize;
    let elmin = pop.elmin;
    let err_phase = if pop.err[1] > 0.0 { pop.err[1] } else { 0.01 };
    let err_el = if pop.err[2] > 0.0 { pop.err[2] } else { 0.005 };
    let eratio0 = if pop.eratio[0] > 0.0 {
        pop.eratio[0]
    } else {
        50.0
    };
    let plan_for_var = pop.sigplan;
    let varerr = move |sys: i32, el: f64, ty: i32, fidx: i32| -> f64 {
        let sinel = el.sin().max(0.1);
        let fact = if ty == 1 { eratio0 } else { 1.0 };
        let a = fact * err_phase;
        let b = fact * err_el;
        let mut v = a * a + b * b / (sinel * sinel);
        if ty == 0 && fidx > 0 {
            let fnum =
                mrtk_io::sigplan::freq_idx2freq_num(sys as u32, fidx as usize, Some(&plan_for_var));
            if fnum == 2 {
                v *= (2.55f64 / 1.55).powi(2);
            }
        }
        v
    };
    let mut out = Vec::new();

    for epobs in epoch_rows {
        let time = epobs[0].time;
        let t = unix_time(time);
        runtime.update(time);
        let spobs = ppprtk_spp_obs(&epobs, &inputs.nav, pop);
        let (sppok, spp_solution) = spp_seed(&mut seed, &epobs, &inputs.nav, pop, None);
        if let Some(solution) = spp_solution.as_ref() {
            propagate_spp_ssat(&mut engine, &spobs, solution);
        }
        if !sppok && pop.dynamics == 0 {
            continue;
        }
        let single_stat = if sppok { SOLQ_SINGLE } else { SOLQ_NONE };
        let sol_time = seed.sol.time;
        engine.tt = if engine.prev_time == 0.0 {
            0.0
        } else {
            t - engine.prev_time
        };
        mrtk_ppprtk::engine::apply_maxobsloss_reset(&mut engine, pop.maxobsloss_s);
        if treset.sec == 0 {
            treset = time;
        }
        if pop.regularly != 0 && time.timediff(&treset).abs() >= pop.regularly as f64 {
            engine.x.fill(0.0);
            engine.float_count = 0;
            engine.tupd_gps_s = 0.0;
            // rtkpos recomputes tt from sol.time on the next epoch even though
            // this early return skipped udstate; advance the epoch clock here.
            engine.prev_time = t;
            clas_filreset = false;
            treset = time;
            // upstream rtkpos drops the Single fallback when this epoch's SPP
            // seed itself failed (including TDCP jump rejection).
            seed.sol.stat = if sppok { SOLQ_SINGLE } else { SOLQ_NONE };
            seed.sol.refid = 0;
            if let Some(st) = statout.as_mut() {
                st.write_ppprtk(&engine, sol_time, seed.sol.stat, seed.sol.rr, nf);
            }
            out.push(seed.sol);
            continue;
        }
        let meas_obs: Vec<_> = epobs
            .iter()
            .map(|o| mrtk_ppprtk::meas::meas_obs_from_rinex(o))
            .collect();
        let (raw_bias_obs, raw_slip_obs, raw_ud_sats) =
            mrtk_ppprtk::meas::MeasAssembler::udstate_obs(&meas_obs, &pop.sigplan);
        let mut inp = EpochInput {
            adaptive_iono: pop.ionoopt == 9,
            forgetion: if pop.forgetion > 0.0 {
                pop.forgetion
            } else {
                0.3
            },
            afgainion: if pop.afgainion > 0.0 {
                pop.afgainion
            } else {
                3.0
            },
            elmaskhold: pop.elmaskhold,
            varholdamb: if pop.varholdamb > 0.0 {
                pop.varholdamb
            } else {
                0.001
            },
            partial_ar: pop.posopt[6] != 0,
            dynamics: pop.dynamics != 0,
            time_gps_s: t,
            sol_rr: seed.sol.rr,
            obs: raw_ud_sats,
            bias_obs: raw_bias_obs,
            slip_obs: raw_slip_obs,
            tropmapf_base: Vec::new(),
            posopt: pop.posopt,
            ddopt: mrtk_ppprtk::ddres::DdresOpt {
                nf,
                iono_est: true,
                trop_est: pop.tropopt >= 3,
                trop_estg: pop.tropopt == 4,
                glomodear: pop.glomodear,
                qzsmodear: pop.qzsmodear,
                lam_carr0: CLIGHT / 1.57542e9,
                elmaskar: pop.elmaskar,
            },
            varerr: &varerr,
            udion_params: mrtk_ppprtk::udstate::UdionParams {
                std1: if pop.std[1] > 0.0 { pop.std[1] } else { 0.01 },
                prn1: if pop.prn[1] > 0.0 { pop.prn[1] } else { 1e-3 },
                prnionomax: if pop.prnionomax > 0.0 {
                    pop.prnionomax
                } else {
                    0.05
                },
                maxout: pop.maxout.max(1) as u32,
                adaptive: pop.ionoopt == 9,
            },
            udbias_params: mrtk_ppprtk::udstate::UdbiasParams {
                maxout: pop.maxout.max(1) as u32,
                minlock: pop.minlock.max(0),
                prn0: if pop.prn[0] > 0.0 { pop.prn[0] } else { 1e-3 },
                std0: if pop.std[0] > 0.0 { pop.std[0] } else { 100.0 },
                modear_inst: false,
                ionoopt_iflc: pop.ionoopt == IONOOPT_IFLC,
            },
            std2_trop: if pop.std[2] > 0.0 { pop.std[2] } else { 0.005 },
            prn2_trop: if pop.prn[2] > 0.0 { pop.prn[2] } else { 1e-4 },
            trop_estg: pop.tropopt == 4,
            stats_tconstiono: if pop.stats_tconstiono > 0.0 {
                pop.stats_tconstiono
            } else {
                100.0
            },
            thresslip: if pop.thresslip > 0.0 {
                pop.thresslip
            } else {
                0.05
            },
            elmaskar: pop.elmaskar,
            glomodear: pop.glomodear,
            qzsmodear: pop.qzsmodear,
            thresar: if pop.thresar[0] > 0.0 {
                pop.thresar[0]
            } else {
                3.0
            },
            alphaar: pop.alphaar.clamp(0, 4) as usize,
            thres_fix: if pop.maxinno_ext[4] > 0.0 {
                pop.maxinno_ext[4]
            } else {
                5.0
            },
            posvar_ar_gate: pop.thresar[1],
            maxinno: if pop.maxinno > 0.0 { pop.maxinno } else { 30.0 },
            maxinno_ext: pop.maxinno_ext,
            minamb: pop.minamb.max(1) as usize,
            corrmat_t: 0.0,
            floatcnt: pop.floatcnt,
            maxobsloss_s: pop.maxobsloss_s,
            reassemble: None,
        };

        consume_clas_filreset(&mut engine, &mut clas_filreset, pop.dynamics != 0);
        let outc0: Vec<Vec<u32>> = engine.ssat.iter().map(|s| s.outc.clone()).collect();
        let corr_gap_bridge = engine.tupd_gps_s != 0.0
            && engine.x[0] != 0.0
            && (t - engine.tupd_gps_s).abs() <= mrtk_ppprtk::engine::CLAS_GAP_BRIDGE + 0.005;
        ppp_rtk_time_update(&mut engine, &inp);
        let filter_rr = [engine.x[0], engine.x[1], engine.x[2]];
        let rr3 = if filter_rr.iter().any(|v| *v != 0.0) {
            filter_rr
        } else {
            [seed.sol.rr[0], seed.sol.rr[1], seed.sol.rr[2]]
        };
        let pos = ecef2pos(&rr3);
        let nch = if pop.l6mrg != 0 { 2 } else { 1 };
        let corrections_ready = runtime.prepare_corrections([pos[0], pos[1]], t, nch, pop.gridsel);
        if corrections_ready {
            check_clas_facility(
                &runtime.channels,
                &mut clas_lastfac,
                &mut clas_filreset,
                nch,
            );
            detect_clas_phase_discontinuity(
                &mut engine,
                &runtime.channels,
                &runtime.nav_ssr_ch,
                &meas_obs,
                pop,
                nch,
                nf,
            );
        }
        let mut epochs_meas = Vec::new();
        for ch in 0..nch {
            if !corrections_ready {
                break;
            }
            let corr = runtime.channels[ch].current.clone();
            if !corr.in_use {
                continue;
            }
            let grid = runtime.channels[0].grid;
            let tidecorr = mrtk_ppprtk::meas::TideCfg {
                mode: pop.tidecorr,
                station_odisp: if pop.odisp[0].iter().any(|v| *v != 0.0) {
                    Some(pop.odisp[0].as_slice())
                } else {
                    None
                },
                oloads: if oloads.is_empty() {
                    None
                } else {
                    Some(oloads.as_slice())
                },
                erp: Some(erp),
            };
            let ssat_state = Some(engine.ssat.clone());
            if let Some(epoch) = meas_asm.assemble_epoch_ch(
                ch,
                &meas_obs,
                &corr,
                &grid,
                &inputs.nav,
                &pop.sigplan,
                rr3,
                elmin,
                &tidecorr,
                pop.posopt,
                inputs.rcv_pcv.as_ref(),
                isb.as_ref(),
                ssat_state.as_deref(),
                pop.nf.max(1) as usize,
            ) {
                epochs_meas.push((ch, epoch));
            }
        }
        if epochs_meas.is_empty() {
            if !corrections_ready && corr_gap_bridge {
                restore_outc_gap(&mut engine, &meas_obs, &outc0, nf);
            }
            seed.sol.stat = single_stat;
            if corrections_ready {
                seed.sol.age = correction_age(time, &meas_obs, &runtime.nav_ssr_ch, nch);
            }
            if let Some(st) = statout.as_mut() {
                st.write_ppprtk(&engine, sol_time, seed.sol.stat, seed.sol.rr, nf);
            }
            // fidelity: upstream ppp_rtk_pos reports SOLQ_SINGLE when no
            // correction/grid is available; rtkpos still emits this epoch's
            // SPP seed. drop_unseeded_single suppresses only epochs whose SPP
            // seed itself failed.
            if seed.sol.stat != SOLQ_NONE {
                out.push(seed.sol);
            }
            continue;
        }
        let mut ch_epochs: Vec<Option<mrtk_ppprtk::meas::MeasEpoch>> =
            (0..2).map(|_| None).collect();
        for (ch, epoch) in epochs_meas {
            ch_epochs[ch] = Some(epoch);
        }
        let merge_ready = pop.l6mrg != 0 && ch_epochs[0].is_some() && ch_epochs[1].is_some();
        let first_epoch = if merge_ready {
            ch_epochs[0].as_ref().unwrap()
        } else {
            ch_epochs.iter().flatten().next().unwrap()
        };
        let reasm_data = first_epoch.reasm.clone();
        let tide_disp = first_epoch.tide_disp;
        let reasm_closure = move |rr_new: &[f64; 3], ssat: &[mrtk_ppprtk::resamb::SsatAr]| {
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
            inp.slip_obs = ep0.slip_obs.clone();
            inp.tropmapf_base = ep0.tropmapf_base.clone();
        } else {
            inp.obs = first_epoch.obs.clone();
            inp.slip_obs = first_epoch.slip_obs.clone();
            inp.tropmapf_base = first_epoch.tropmapf_base.clone();
        }
        inp.reassemble = Some(&reasm_closure);

        if merge_ready {
            let ep0 = ch_epochs[0].as_ref().unwrap();
            let ep1 = ch_epochs[1].as_ref().unwrap();
            let reasm_data_ch = [ep0.reasm.clone(), ep1.reasm.clone()];
            let tide_disp_ch = [ep0.tide_disp, ep1.tide_disp];
            let reasm_multi_closure =
                move |rr_new: &[f64; 3], ssat: &[mrtk_ppprtk::resamb::SsatAr]| {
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
            let mut merge_input = MergeEpochInput {
                obs_ch: vec![ep0.obs.clone(), ep1.obs.clone()],
                tropmapf_base_ch: vec![ep0.tropmapf_base.clone(), ep1.tropmapf_base.clone()],
                rover_order: meas_obs.iter().map(|o| o.sat).collect(),
                mode: pop.l6mrg,
                same_facility: clas_same_facility(&runtime.channels, &clas_lastfac),
                reassemble: None,
            };
            merge_input.reassemble = Some(&reasm_multi_closure);
            ppp_rtk_epoch_multi_after_time_update(&mut engine, &inp, &merge_input);
        } else {
            ppp_rtk_epoch_after_time_update(&mut engine, &inp);
        }

        if engine.sol_position_written() {
            save_snr_epilogue(&mut engine, &meas_obs, nf);
            let engine_stat = engine.sol.stat;
            update_fix_slip_epilogue(&mut engine, engine_stat, nf);
        }
        let age = correction_age(time, &meas_obs, &runtime.nav_ssr_ch, nch);
        if engine.sol.stat == mrtk_ppprtk::engine::SOLQ_NONE {
            seed.sol.age = age;
            if engine.sol_position_written() {
                seed.sol.rr[0..3].copy_from_slice(&engine.sol.rr[0..3]);
                seed.sol.qr = engine.sol.qr;
            }
            seed.sol.stat = single_stat;
            if let Some(st) = statout.as_mut() {
                st.write_ppprtk(&engine, sol_time, seed.sol.stat, seed.sol.rr, nf);
            }
            // fidelity: upstream maps a failed PPP-RTK epoch back to
            // SOLQ_SINGLE rather than suppressing the seeded SPP solution.
            if seed.sol.stat != SOLQ_NONE {
                out.push(seed.sol);
            }
            continue;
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
        let refid = clas_nmea_refid(&runtime.channels, nch);
        let rr_state = if fixed { &engine.xa } else { &engine.x };
        let rr = [
            rr_state[0],
            rr_state[1],
            rr_state[2],
            seed.sol.rr[3],
            seed.sol.rr[4],
            seed.sol.rr[5],
        ];
        seed.sol = Sol {
            time: sol_time,
            rr,
            qr,
            qv: [0.0; 6],
            stat: engine.sol.stat,
            ns: engine.sol.ns as i32,
            age,
            ratio: engine.sol.ratio,
            refid,
        };
        if let Some(st) = statout.as_mut() {
            st.write_ppprtk(&engine, sol_time, seed.sol.stat, seed.sol.rr, nf);
        }
        out.push(seed.sol);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::ppprtk_spp_obs;
    use mrtk_io::sig::satno;
    use mrtk_io::NavSys;
    use mrtk_opt::types::PrcOpt;

    #[test]
    fn clas_seed_uses_upstream_galileo_slot2_frequency() {
        let mut obs = mrtk_io::rinex_obs::Obs::default();
        obs.sat = satno(NavSys::Gal, 1);
        obs.p[0] = 20_000_000.0;
        obs.p[1] = 0.0;
        obs.p[2] = 21_000_000.0;
        obs.snr[2] = 45.0;
        let rows = [&obs];
        let nav = mrtk_nav::eph::Nav::default();
        let pop = PrcOpt {
            nf: 2,
            correction: 6,
            ..PrcOpt::default()
        };
        let out = ppprtk_spp_obs(&rows, &nav, &pop);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].freq2_idx, 2);
        assert_eq!(out[0].p2, 21_000_000.0);
        assert_eq!(out[0].snr2, 45.0);
    }
}

/// fidelity: PMODE_SSR2OSR/PMODE_SSR2OSR_FIXED branch of upstream rtkpos.
/// The application-side conversion reuses the same correction retrieval and
/// per-satellite VRS measurement assembly as the generation lane, but the
/// receiver coordinate is the current SPP seed (or the fixed rover position),
/// exactly as upstream `clas_ssr2osr`; no second positioning solver is run.
/// Converted pseudo-observations are internal to the epoch and the externally
/// visible solution is the seed coordinate with SOLQ_PPP, correction count and
/// SSR age metadata. The detailed `.stat` writer preserves upstream's mixed
/// seed/conversion satellite-state surface rather than treating it as a second
/// positioning solver output.
pub(crate) fn procpos_ssr2osr(
    inputs: &Inputs,
    ts: Gtime,
    te: Gtime,
    tint: f64,
    pop: &PrcOpt,
    fopt: &FilOpt,
    mut statout: Option<&mut PostStatWriter>,
) -> Vec<Sol> {
    use std::collections::BTreeMap;

    const SOLQ_PPP: i32 = 6;

    let (grid, oloads, _isb, l2c) = load_resources(fopt, pop);
    let Some(grid_pos) = grid else {
        return Vec::new();
    };
    let mut runtime = PostClasRuntime::new(inputs.clas_plan.clone(), grid_pos);
    let mut meas_asm = mrtk_ppprtk::meas::MeasAssembler::default();
    meas_asm.snrmask = mrtk_core::misc::SnrMask {
        ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
        mask: pop.snrmask.mask,
    };
    meas_asm.l2c_shift_cycles = if pop.phasshft == 1 {
        l2c.as_ref().map(|t| t.bias(&pop.rectype[0])).unwrap_or(0.0)
    } else {
        0.0
    };
    let empty_erp = mrtk_io::erp::Erp::default();
    let erp = inputs.erp.as_ref().unwrap_or(&empty_erp);
    let mut seed = SeedState::default();

    let mut epochs: BTreeMap<(i64, i64), Vec<&mrtk_io::rinex_obs::Obs>> = BTreeMap::new();
    for o in inputs.obs.iter().filter(|o| {
        o.rcv == 1
            && screent_input(o.time, ts, te, tint)
            && mrtk_io::sig::satno2sysprn(o.sat)
                .map(|(sys, _)| input_navsys_allows(sys, o.sat, pop.navsys as u32))
                .unwrap_or(false)
    }) {
        epochs
            .entry((o.time.sec, (o.time.frac * 1e6) as i64))
            .or_default()
            .push(o);
    }
    let mut epoch_rows: Vec<_> = epochs.into_values().collect();
    if pop.soltype == 1 {
        epoch_rows.reverse();
    }

    let mut out = Vec::new();
    let mut rr_state = [0.0; 3];
    for epobs in epoch_rows {
        let time = epobs[0].time;
        let t = unix_time(time);
        runtime.update(time);
        let (sppok, seed_solution) = spp_seed(
            &mut seed,
            &epobs,
            &inputs.nav,
            pop,
            Some(&runtime.nav_ssr_ch[..mrtk_clas::ssr::MAXSAT]),
        );
        if !sppok && pop.dynamics == 0 {
            continue;
        }

        if pop.mode == 11 {
            rr_state = pop.ru;
        } else if seed.sol.rr[..3].iter().map(|v| v * v).sum::<f64>().sqrt() > 0.0 {
            rr_state.copy_from_slice(&seed.sol.rr[..3]);
        }
        let pos = ecef2pos(&rr_state);
        let meas_obs: Vec<_> = epobs
            .iter()
            .map(|o| mrtk_ppprtk::meas::meas_obs_from_rinex(o))
            .collect();

        let mut sol = seed.sol;
        /* fidelity: rtkpos suppresses the SPP fallback before entering the
        SSR2OSR branch. A successful conversion overwrites this with SOLQ_PPP;
        otherwise drop_unseeded_single removes an unseeded/stale single row. */
        if pop.outsingle == 0 {
            sol.stat = SOLQ_NONE;
        }
        let mut vrs_epoch = None;
        let corrections_ready = runtime.prepare_corrections([pos[0], pos[1]], t, 1, pop.gridsel);
        /* fidelity: upstream clas_ssr2osr exposes the seed as SINGLE when grid
        or correction-bank lookup fails; zdres failure alone leaves the suppressed
        state unchanged. */
        if !corrections_ready {
            sol.stat = SOLQ_SINGLE;
        }
        if corrections_ready {
            sol.age = correction_age(time, &meas_obs, &runtime.nav_ssr_ch, 1);
            let corr = runtime.channels[0].current.clone();
            if corr.in_use {
                let grid = runtime.channels[0].grid;
                let tidecorr = mrtk_ppprtk::meas::TideCfg {
                    mode: pop.tidecorr,
                    station_odisp: if pop.odisp[0].iter().any(|v| *v != 0.0) {
                        Some(pop.odisp[0].as_slice())
                    } else {
                        None
                    },
                    oloads: if oloads.is_empty() {
                        None
                    } else {
                        Some(oloads.as_slice())
                    },
                    erp: Some(erp),
                };
                if let Some(vrs) = meas_asm.assemble_vrs_epoch(
                    &meas_obs,
                    &corr,
                    &grid,
                    &inputs.nav,
                    &pop.sigplan,
                    rr_state,
                    pop.elmin,
                    &tidecorr,
                    pop.posopt,
                    &pop.rnxopt[0],
                    inputs.rcv_pcv.as_ref(),
                ) {
                    if !vrs.sats.is_empty() {
                        sol.rr[..3].copy_from_slice(&rr_state);
                        sol.time = time;
                        sol.stat = SOLQ_PPP;
                        sol.ns = vrs.sats.len() as i32;
                        sol.age = correction_age(time, &meas_obs, &runtime.nav_ssr_ch, 1);
                        sol.ratio = 0.0;
                        sol.refid = 0;
                    }
                    vrs_epoch = Some(vrs);
                }
            }
        }
        if !sppok && sol.stat == SOLQ_SINGLE {
            sol.stat = SOLQ_NONE;
        }
        if let Some(st) = statout.as_mut() {
            st.write_ssr2osr(
                sol.time,
                sol.stat,
                [rr_state[0], rr_state[1], rr_state[2], 0.0, 0.0, 0.0],
                pop,
                seed_solution.as_ref(),
                &epobs,
                vrs_epoch.as_ref(),
            );
        }
        /* fidelity: upstream writes the SSR2OSR conversion result into the
        same rtk->sol object consumed as the next mandatory-SPP warm start.
        In fixed mode that makes the configured rover coordinate the next
        seed initial position even though no positioning solver ran here. */
        seed.sol = sol;
        out.push(sol);
    }
    out
}
