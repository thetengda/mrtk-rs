//! PPP-AR integer ambiguity resolution — fidelity port of mrtk_ppp_ar.c.
//!
//! Three-step ILS cascade: extra wide-lane (nf>=3 only), wide-lane (L1-L2 rounding),
//! narrow-lane (full LAMBDA search with ratio test and partial-AR exclusion). Fixed
//! integers enter the filter as pseudo-measurement constraints with CONST_AMB variance.
use crate::ppp::{filter_update, ib, Ppp};
use mrtk_core::coord::CLIGHT;
use mrtk_io::rinex_obs::Obs;
use mrtk_nav::satpos::NavSys;

const MIN_AMB_RES: usize = 4;
const CONST_AMB: f64 = 0.01;
const MAX_STD_FIX: f64 = 0.15;
const MIN_MATCH_RATE: f64 = 0.10;
const REL_MATCH_RATE: f64 = 0.90;
const CONST_AMB_BDS: f64 = 0.05;
const CONST_AMB_BDS_B2A: f64 = 0.10;
const CONST_AMB_GAL_E6: f64 = 0.10;
const CONST_AMB_EWL: f64 = 0.10;
const STEP_EWL: usize = 0;
const STEP_WL: usize = 1;
const STEP_NL: usize = 2;
const MAX_FRAC_WL_FIX: f64 = 0.20;
const MAX_STD_WL_FIX: f64 = 1.00;

fn sqr(x: f64) -> f64 {
    x * x
}

fn ar_time(ppp: &Ppp) -> String {
    crate::ppp::fmt_time_short(ppp.sol_time)
}

/// fidelity: norm(std,3) where std[i]=sqrt(P[ii]) and upstream dot()
/// accumulates backward from index 2 to 0.
fn norm_pos_std(p: &[f64], nx: usize) -> f64 {
    let s0 = p[0].sqrt();
    let s1 = p[1 + nx].sqrt();
    let s2 = p[2 + 2 * nx].sqrt();
    let mut dot = 0.0;
    dot += s2 * s2;
    dot += s1 * s1;
    dot += s0 * s0;
    dot.sqrt()
}

/// fidelity: exc_sat_sd — per-satellite gate inside one system's SD generation:
/// configured exclusion, system membership, arsys mask, vsat and elevation
fn exc_sat_sd(ppp: &Ppp, obs: &Obs, exc: bool, el: f64, sysbit: i32) -> bool {
    let elmask = ppp.opt.elmin.max(ppp.opt.elmaskar);
    if exc {
        return false;
    }
    let (navsys, prn) = mrtk_nav::satpos::satsys(obs.sat);
    let plain = match navsys {
        NavSys::Gps => 0x01i32,
        NavSys::Sbs => 0x02,
        NavSys::Glo => 0x04,
        NavSys::Gal => 0x08,
        NavSys::Qzs => 0x10,
        NavSys::Cmp => 0x20,
        NavSys::Irn => 0x40,
    };
    /* fidelity: satsys_bd2 — the CMP band reports SYS_BD2(0x100) for configured
    BD2-generation satellites */
    let bd2aware = if navsys == NavSys::Cmp {
        mrtk_nav::bds::satsys_bd2_cmp(prn)
    } else {
        plain
    };
    if bd2aware & sysbit == 0 {
        return false;
    }
    if plain & ppp.opt.arsys == 0 {
        return false;
    }
    if ppp.ssat[(obs.sat - 1) as usize].vsat[0] == 0 || el < elmask {
        return false;
    }
    true
}

/// fidelity: gen_sat_sd — per-system single differences against each system's
/// highest-elevation reference; systems GPS/GAL/CMP/QZS/BD2 in upstream order
#[allow(clippy::too_many_arguments)]
fn gen_sat_sd(
    ppp: &Ppp,
    obs: &[&Obs],
    exc: &[bool],
    azel: &[[f64; 2]],
    sat1: &mut [i32],
    sat2: &mut [i32],
    el1: &mut [f64],
    el2: &mut [f64],
) -> usize {
    let sysloops = [0x01i32, 0x08, 0x20, 0x10, 0x100]; // GPS,GAL,CMP,QZS,BD2
    let n = obs.len();
    let mut ns = 0usize;
    for &sysbit in &sysloops {
        let mut excmask = vec![false; n];
        let mut maxsat = 0i32;
        let mut maxel = 0.0f64;
        for j in 0..n {
            if !exc_sat_sd(ppp, obs[j], exc[j], azel[j][1], sysbit) {
                excmask[j] = true;
                continue;
            }
            if obs[j].l[0] == 0.0 || obs[j].l[1] == 0.0 {
                continue;
            }
            /* exclude IGSO for reference satellite */
            let (navsys, prn) = mrtk_nav::satpos::satsys(obs[j].sat);
            if navsys == NavSys::Cmp && mrtk_nav::bds::is_bds3igso(prn) {
                continue;
            }
            if azel[j][1] > maxel {
                maxel = azel[j][1];
                maxsat = obs[j].sat;
            }
        }
        if maxsat == 0 {
            continue;
        }
        /* sort members by elevation descending (selection sort, upstream order) */
        let mut sats: Vec<(i32, f64)> = Vec::new();
        for j in 0..n {
            if excmask[j] || obs[j].sat == maxsat {
                continue;
            }
            /* fidelity: upstream does not recheck measurement presence while
            sorting members; later WL/N1 gates reject unavailable ambiguities. */
            sats.push((obs[j].sat, azel[j][1]));
        }
        sats.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        for &(s, e) in &sats {
            if ns >= sat1.len() {
                break;
            }
            el1[ns] = e;
            el2[ns] = maxel;
            sat1[ns] = s;
            sat2[ns] = maxsat;
            ns += 1;
        }
    }
    ns
}

/// fidelity: get_wavelength — per slot, the OBSERVED signal's frequency when
/// the slot carries an observation, else the plan's nominal band frequency.
/// The observed-frequency half is load-bearing for receivers whose second
/// slot carries a non-default band (e.g. QZSS L5 where the default pair is
/// L1+L2): a nominal-slot wavelength there decorrelates the wide-lane integer
/// structure and the fraction gate rejects every pair.
fn sat_lam(ppp: &Ppp, sat: i32, obs: &[&Obs]) -> [f64; 2] {
    let (navsys, _) = mrtk_nav::satpos::satsys(sat);
    let o = obs.iter().copied().find(|o| o.sat == sat);
    let mut out = [0.0f64; 2];
    for (i, l) in out.iter_mut().enumerate() {
        /* upstream tests only the resolved observation code, not the
        measurement contents */
        let observed = o.and_then(|o| {
            if o.code.get(i).copied().unwrap_or(0) != 0 {
                Some(crate::ppp::freq_of_obs(ppp, navsys, sat, o, i))
            } else {
                None
            }
        });
        let f = match observed {
            Some(f) if f > 0.0 => f,
            _ => crate::ppp::freq_of(ppp, navsys, sat, i),
        };
        *l = if f > 0.0 { CLIGHT / f } else { 0.0 };
    }
    out
}

/// fidelity: search_amb_wl — round the widelane float ambiguity per SD pair;
/// reject when fraction or std exceeds thresholds. Returns count fixed.
#[allow(clippy::too_many_arguments)]
fn search_amb_wl(
    ppp: &mut Ppp,
    obs: &[&Obs],
    x: &[f64],
    p: &[f64],
    sat1: &mut [i32],
    sat2: &mut [i32],
    ns: usize,
    sat1s: &mut [i32],
    sat2s: &mut [i32],
    a: &mut [f64],
    nn: &mut [f64],
    d: &mut [f64],
) -> usize {
    let nx = x.len();
    let mut na = 0usize;
    for i in 0..ns {
        if sat1[i] <= 0 || sat2[i] <= 0 {
            continue;
        }
        let j1 = ib(sat1[i], 0);
        let j2 = ib(sat1[i], 1);
        let k1 = ib(sat2[i], 0);
        let k2 = ib(sat2[i], 1);
        if x[j1] == 0.0 || x[j2] == 0.0 || x[k1] == 0.0 || x[k2] == 0.0 {
            if std::env::var("PPP_AR_DEBUG").is_ok() {
                eprintln!(
                    "ar: {} wl excl sat{} x=zero ({:.3} {:.3} {:.3} {:.3})",
                    ar_time(ppp),
                    sat1[i],
                    x[j1],
                    x[j2],
                    x[k1],
                    x[k2]
                );
            }
            sat1[i] = 0;
            sat2[i] = 0;
            continue;
        }
        let lam = sat_lam(ppp, sat1[i], obs);
        if lam[0] == 0.0 || lam[1] == 0.0 {
            if std::env::var("PPP_AR_DEBUG").is_ok() {
                eprintln!("ar: {} wl excl sat{} lam=zero", ar_time(ppp), sat1[i]);
            }
            sat1[i] = 0;
            sat2[i] = 0;
            continue;
        }
        let b = (x[j1] / lam[0] - x[j2] / lam[1]) - (x[k1] / lam[0] - x[k2] / lam[1]);
        let n = (b + 0.5).floor();
        let frac = (n - b).abs();
        let mut var = p[j1 + j1 * nx] / sqr(lam[0]) + p[j2 + j2 * nx] / sqr(lam[1])
            - 2.0 * p[j1 + j2 * nx] / (lam[0] * lam[1]);
        var += p[k1 + k1 * nx] / sqr(lam[0]) + p[k2 + k2 * nx] / sqr(lam[1])
            - 2.0 * p[k1 + k2 * nx] / (lam[0] * lam[1]);
        if var.sqrt() > MAX_STD_WL_FIX || frac > MAX_FRAC_WL_FIX {
            if std::env::var("PPP_AR_DEBUG").is_ok() {
                eprintln!(
                    "ar: {} wl excl sat{} sig={:.4} frac={:.4}",
                    ar_time(ppp),
                    sat1[i],
                    var.sqrt(),
                    frac
                );
            }
            sat1[i] = 0;
            sat2[i] = 0;
            continue;
        }
        sat1s[na] = sat1[i];
        sat2s[na] = sat2[i];
        a[na] = b;
        nn[na] = n;
        d[j1 + na * nx] = 1.0 / lam[0];
        d[j2 + na * nx] = -1.0 / lam[1];
        d[k1 + na * nx] = -1.0 / lam[0];
        d[k2 + na * nx] = 1.0 / lam[1];
        ppp.ssat[(sat1s[na] - 1) as usize].fix[1] = 1;
        ppp.ssat[(sat2s[na] - 1) as usize].fix[1] = 1;
        na += 1;
    }
    na
}

/// fidelity: gen_sd_matrix_n1 — N1 (L1) narrow-lane SD design matrix plus a=D'x, Q=D'PD
#[allow(clippy::too_many_arguments)]
fn gen_sd_matrix_n1(
    ppp: &Ppp,
    obs: &[&Obs],
    x: &[f64],
    p: &[f64],
    sat1: &[i32],
    sat2: &[i32],
    ns: usize,
    sat1s: &mut [i32],
    sat2s: &mut [i32],
    a: &mut [f64],
    q: &mut [f64],
    d: &mut [f64],
) -> usize {
    let nx = x.len();
    for v in d.iter_mut() {
        *v = 0.0;
    }
    let mut na = 0usize;
    let mut ind = Vec::new();
    for i in 0..ns {
        if sat1[i] <= 0 || sat2[i] <= 0 {
            continue;
        }
        let j = ib(sat1[i], 0);
        let k = ib(sat2[i], 0);
        if x[j] == 0.0 || x[k] == 0.0 {
            continue;
        }
        let lam = sat_lam(ppp, sat1[i], obs);
        if lam[0] == 0.0 {
            continue;
        }
        sat1s[na] = sat1[i];
        sat2s[na] = sat2[i];
        d[j + na * nx] = 1.0 / lam[0];
        d[k + na * nx] = -1.0 / lam[0];
        ind.push((j, k));
        na += 1;
    }
    for jj in 0..na {
        let (j0, j1) = ind[jj];
        a[jj] = d[j0 + jj * nx] * x[j0] + d[j1 + jj * nx] * x[j1];
        if std::env::var("PPP_AR_DEBUG").is_ok() {
            let frac = a[jj] - a[jj].round();
            eprintln!(
                "ar: {} n1 sat{}-{} a={:.3} frac={:+.3}",
                ar_time(ppp),
                sat1s[jj],
                sat2s[jj],
                a[jj],
                frac
            );
        }
        for ii in jj..na {
            let (i0, i1) = ind[ii];
            let mut qq = d[i0 + ii * nx] * p[i0 + j0 * nx] * d[j0 + jj * nx];
            qq += d[i0 + ii * nx] * p[i0 + j1 * nx] * d[j1 + jj * nx];
            qq += d[i1 + ii * nx] * p[i1 + j0 * nx] * d[j0 + jj * nx];
            qq += d[i1 + ii * nx] * p[i1 + j1 * nx] * d[j1 + jj * nx];
            q[ii + jj * na] = qq;
            q[jj + ii * na] = qq;
        }
    }
    na
}

/// fidelity: search_amb_lambda — LAMBDA ILS with ratio test, match-rate threshold
/// adaptation, per-satellite exclusion flags for partial AR
#[allow(clippy::too_many_arguments)]
fn search_amb_lambda(
    ppp: &mut Ppp,
    sat1s: &[i32],
    sat2s: &[i32],
    q: &[f64],
    a: &[f64],
    nn: &mut [f64],
    na: usize,
    exc_sat_flag: &mut [bool],
) -> usize {
    const THRES_FACT: [f64; 5] = [5.0, 5.0, 3.0, 2.0, 1.5];
    for f in exc_sat_flag.iter_mut() {
        *f = false;
    }
    let mut s = [0.0f64; 2];
    let info = mrtk_rtk::lambda::lambda(na, 2, &a[..na], &q[..na * na], &mut nn[..na * 2], &mut s);
    if info != 0 || s[0] <= 0.0 {
        for i in 0..na {
            exc_sat_flag[(sat1s[i] - 1) as usize] = true;
        }
        return 0;
    }
    let mut thres = ppp.opt.thresar[0];
    if na - MIN_AMB_RES < THRES_FACT.len() {
        thres *= THRES_FACT[na - MIN_AMB_RES];
    }
    let mut nm = 0usize;
    for i in 0..na {
        if (nn[i] - nn[i + na]).abs() < 0.001 {
            nm += 1;
        } else {
            exc_sat_flag[(sat1s[i] - 1) as usize] = true;
        }
    }
    let rate = nm as f64 / na as f64;
    if rate > REL_MATCH_RATE {
        thres *= 0.8;
    }
    if rate < MIN_MATCH_RATE {
        thres = 99.99;
    }
    ppp.ratio = (s[1] / s[0]).min(999.9) as f32;
    if std::env::var("PPP_AR_DEBUG").is_ok() {
        eprintln!(
            "ar: {} nl na={} ratio={:.2} thres={:.2} rate={:.2} fracs={:?}",
            ar_time(ppp),
            na,
            s[1] / s[0],
            thres,
            rate,
            a[..na].iter().map(|v| v - v.round()).collect::<Vec<_>>()
        );
    }
    if s[1] / s[0] < thres {
        return 0;
    }
    for i in 0..na {
        ppp.ssat[(sat1s[i] - 1) as usize].fix[0] = 2;
        ppp.ssat[(sat2s[i] - 1) as usize].fix[0] = 2;
    }
    na
}

/// test entry matching the private upstream search_amb_lambda lane. Hidden
/// because production code should continue through ppp_amb_ils.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn search_amb_lambda_entry(
    ppp: &mut Ppp,
    sat1s: &[i32],
    sat2s: &[i32],
    q: &[f64],
    a: &[f64],
    nn: &mut [f64],
    na: usize,
    exc_sat_flag: &mut [bool],
) -> usize {
    search_amb_lambda(ppp, sat1s, sat2s, q, a, nn, na, exc_sat_flag)
}

/// variance of one integer-constraint pseudo-measurement. fidelity: the
/// system/frequency de-weighting table in upstream update_states.
fn constraint_variance(
    sat: i32,
    frq: usize,
    step: usize,
    plan: Option<&mrtk_io::sigplan::SigPlan>,
) -> f64 {
    let (navsys, prn) = mrtk_nav::satpos::satsys(sat);
    let sys = if navsys == NavSys::Cmp {
        mrtk_nav::bds::satsys_bd2_cmp(prn)
    } else {
        match navsys {
            NavSys::Gps => 0x01,
            NavSys::Gal => 0x08,
            NavSys::Qzs => 0x10,
            NavSys::Glo => 0x04,
            NavSys::Sbs => 0x02,
            NavSys::Irn => 0x40,
            NavSys::Cmp => 0x20,
        }
    };
    let mut var = sqr(CONST_AMB);
    if sys & mrtk_nav::bds::SYS_BD2 != 0 {
        var = sqr(CONST_AMB_BDS);
    }
    if sys & mrtk_nav::bds::SYS_CMP != 0 {
        var = sqr(CONST_AMB_BDS);
        if mrtk_io::sigplan::freq_idx2freq_num(mrtk_io::sigplan::SYS_CMP, frq, plan) == 5 {
            var = sqr(CONST_AMB_BDS_B2A);
        }
    }
    if step == STEP_EWL {
        if sys & 0x01 != 0 {
            var = sqr(CONST_AMB_EWL);
        } else if sys & 0x10 != 0 {
            // QZSS keeps CONST_AMB in the upstream switch fall-through.
        } else if sys & (mrtk_nav::bds::SYS_CMP | mrtk_nav::bds::SYS_BD2) != 0 {
            var = sqr(CONST_AMB_EWL);
        } else if sys & 0x08 != 0
            && mrtk_io::sigplan::freq_idx2freq_num(mrtk_io::sigplan::SYS_GAL, frq, plan) == 6
        {
            var = sqr(CONST_AMB_GAL_E6);
        }
    }
    var
}

/// fidelity: update_states — integer constraints as pseudo-measurements, b=N-a,
/// R diagonal with upstream system/frequency-dependent variances, one filter update
#[allow(clippy::too_many_arguments)]
fn update_states(
    x: &mut [f64],
    p: &mut [f64],
    d: &[f64],
    nn: &[f64],
    a: &[f64],
    na: usize,
    sats: &[i32],
    frqs: &[usize],
    step: usize,
) -> bool {
    if na == 0 {
        return true;
    }
    let plan = mrtk_io::sigplan::SigPlan::default_layout();
    let mut b = vec![0.0; na];
    let mut r = vec![0.0; na * na];
    for i in 0..na {
        b[i] = nn[i] - a[i];
        r[i + i * na] = constraint_variance(sats[i], frqs[i], step, Some(&plan));
    }
    filter_update(x, p, d, &b, &r, na)
}

/// fidelity: exc_sat_par — drop the lowest-elevation flagged pair (partial AR)
pub fn exc_sat_par(
    sat1: &mut [i32],
    sat2: &mut [i32],
    el1: &[f64],
    ns: usize,
    exc_sat_flag: &[bool],
) {
    // fidelity: upstream penalizes the elevation by π/2 for BD2 (all), BDS-3
    // IGSO (default C06-C08) and every QZS satellite — the flagged low-elevation
    // geometry of those constellations is excluded first in partial AR
    let offset = std::f64::consts::PI / 2.0;
    let mut minidx: i32 = -1;
    let mut minel = 9999.9f64;
    for i in 0..ns {
        if sat1[i] == 0 || !exc_sat_flag[(sat1[i] - 1) as usize] {
            continue;
        }
        let (sys, prn) = mrtk_nav::satpos::satsys(sat1[i]);
        let mut el = el1[i];
        match sys {
            mrtk_nav::satpos::NavSys::Qzs => el -= offset,
            mrtk_nav::satpos::NavSys::Cmp => {
                // BDS prn<=18 is generation 2 (bds_gen); BDS-3 IGSO default
                // list C06-C08 — unreachable under the <=18 split but kept for
                // upstream structural fidelity
                if (1..=18).contains(&prn) || (6..=8).contains(&prn) {
                    el -= offset;
                }
            }
            _ => {}
        }
        if el < minel {
            minidx = i as i32;
            minel = el;
        }
    }
    if minidx >= 0 {
        sat1[minidx as usize] = 0;
        sat2[minidx as usize] = 0;
    }
}

/// fidelity: ppp_amb_ILS — EWL/WL/NL cascade. Returns 0=float, 1=WL-fixed, 2=NL-fixed.
/// nf=2 scope: no EWL (upstream returns na=0 there for nf<3, harmless no-op).
#[allow(clippy::too_many_arguments)]
pub fn ppp_amb_ils(
    ppp: &mut Ppp,
    obs: &[&Obs],
    exc: &[bool],
    azel: &[[f64; 2]],
    x: &mut [f64],
    p: &mut [f64],
) -> i32 {
    const MAXPAIR: usize = 64;
    let nx = x.len();
    let mut sat1 = [0i32; MAXPAIR];
    let mut sat2 = [0i32; MAXPAIR];
    let mut el1 = [0.0f64; MAXPAIR];
    let mut el2 = [0.0f64; MAXPAIR];
    let ns = gen_sat_sd(
        ppp, obs, exc, azel, &mut sat1, &mut sat2, &mut el1, &mut el2,
    );
    if std::env::var("PPP_AR_DEBUG").is_ok() {
        eprintln!("ar: {} ns={} wl-next", ar_time(ppp), ns);
    }
    if ns == 0 {
        return 0;
    }
    let mut sat1s = [0i32; MAXPAIR];
    let mut sat2s = [0i32; MAXPAIR];
    let mut frqs = [0usize; MAXPAIR];
    let mut a = [0.0f64; MAXPAIR];
    let mut nn = [0.0f64; MAXPAIR * 2];
    let mut d = vec![0.0f64; nx * MAXPAIR];
    let mut q = vec![0.0f64; MAXPAIR * MAXPAIR];

    // wide-lane
    let na = search_amb_wl(
        ppp, obs, x, p, &mut sat1, &mut sat2, ns, &mut sat1s, &mut sat2s, &mut a, &mut nn, &mut d,
    );
    if std::env::var("PPP_AR_DEBUG").is_ok() {
        eprintln!("ar: {} wl na={}", ar_time(ppp), na);
    }
    if na == 0 {
        ppp.age = 0.0;
        return 0;
    }
    for f in frqs.iter_mut().take(na) {
        *f = 1;
    }
    if !update_states(x, p, &d, &nn, &a, na, &sat1s, &frqs, STEP_WL) {
        return 0;
    }
    let xp = x.to_vec();
    let pp = p.to_vec();

    // narrow-lane gate on position std — fidelity: norm(std)<thresar[1]
    let std3 = norm_pos_std(p, nx);
    if std::env::var("PPP_AR_DEBUG").is_ok() {
        eprintln!(
            "ar: {} nl gate std3={:.4} thres={}",
            ar_time(ppp),
            std3,
            ppp.opt.thresar[1]
        );
    }
    if std3 >= ppp.opt.thresar[1] {
        return 1;
    }
    let mut na = 0usize;
    let mut iter = 0;
    let mut exhausted = true;
    let mut exc_sat_flag = vec![false; ppp.ssat.len()];
    for it in 0..ppp.opt.armaxiter {
        iter = it;
        let na1 = gen_sd_matrix_n1(
            ppp, obs, x, p, &sat1, &sat2, ns, &mut sat1s, &mut sat2s, &mut a, &mut q, &mut d,
        );
        if na1 < MIN_AMB_RES {
            na = 0;
            exhausted = false;
            break;
        }
        na = search_amb_lambda(ppp, &sat1s, &sat2s, &q, &a, &mut nn, na1, &mut exc_sat_flag);
        if na > 0 {
            exhausted = false;
            break;
        }
        exc_sat_par(&mut sat1, &mut sat2, &el1, ns, &exc_sat_flag);
    }
    if exhausted && ppp.opt.armaxiter > 0 {
        iter = ppp.opt.armaxiter;
    }
    ppp.age = iter as f32;
    if na == 0 {
        return 1;
    }
    for f in frqs.iter_mut().take(na) {
        *f = 0;
    }
    if !update_states(x, p, &d, &nn, &a, na, &sat1s, &frqs, STEP_NL) {
        return 1;
    }
    // std test post-fix — revert to pre-NL state on failure (fidelity: matcpy back)
    let std3 = norm_pos_std(p, nx);
    if std3 > MAX_STD_FIX {
        for i in 0..na {
            ppp.ssat[(sat1s[i] - 1) as usize].fix[0] = 0;
            ppp.ssat[(sat2s[i] - 1) as usize].fix[0] = 0;
        }
        x.copy_from_slice(&xp);
        p.copy_from_slice(&pp);
        return 1;
    }
    2
}

/// fidelity: ppp_ar entry gate — AR off unless continuous/fix-hold mode and iono EST
pub fn ppp_ar(
    ppp: &mut Ppp,
    obs: &[&Obs],
    exc: &[bool],
    azel: &[[f64; 2]],
    x: &mut [f64],
    p: &mut [f64],
) -> i32 {
    if obs.is_empty() || !ppp.opt.ar || ppp.opt.ionoopt != crate::ppp::IONOOPT_EST {
        return 0;
    }
    ppp_amb_ils(ppp, obs, exc, azel, x, p)
}

/// fidelity: mrtk_ppp_ar.c get_wavelength — per slot: the observed signal's
/// frequency when the slot carries an observation, else the plan's band
/// frequency. upstream resolves the slot through the sigplan; our obs slots
/// are already freq-indexed under the same default layout
pub fn get_wavelength(sat: i32, obs: &[&Obs], lam: &mut [f64]) {
    use mrtk_io::sigplan::{freq_idx2freq_num, freq_num2freq, SigPlan};
    use mrtk_nav::satpos::{satsys, NavSys};
    let plan = SigPlan::default_layout();
    let (navsys, _) = satsys(sat);
    let sysbits = match navsys {
        NavSys::Gps => mrtk_io::sigplan::SYS_GPS,
        NavSys::Glo => mrtk_io::sigplan::SYS_GLO,
        NavSys::Gal => mrtk_io::sigplan::SYS_GAL,
        NavSys::Qzs => mrtk_io::sigplan::SYS_QZS,
        NavSys::Cmp => mrtk_io::sigplan::SYS_CMP,
        NavSys::Sbs => mrtk_io::sigplan::SYS_SBS,
        NavSys::Irn => mrtk_io::sigplan::SYS_IRN,
    };
    let o = obs.iter().find(|o| o.sat == sat);
    for (i, l) in lam.iter_mut().enumerate() {
        let code = o.and_then(|o| o.code.get(i).copied()).filter(|&c| c != 0);
        if let Some(c) = code {
            // observed code wins — the CODE's own band frequency, not the slot's
            let fnum = mrtk_io::sigplan::code2freq_num(c as u8);
            let freq = freq_num2freq(sysbits, fnum, 0, Some(&plan));
            *l = if freq > 0.0 { CLIGHT / freq } else { 0.0 };
        } else {
            let fnum = freq_idx2freq_num(sysbits, i, Some(&plan));
            let freq = freq_num2freq(sysbits, fnum, 0, Some(&plan));
            *l = if freq > 0.0 { CLIGHT / freq } else { 0.0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constraint_variance_matches_upstream_system_frequency_table() {
        let plan = mrtk_io::sigplan::SigPlan::default_layout();
        assert_eq!(
            constraint_variance(1, 1, STEP_WL, Some(&plan)),
            sqr(CONST_AMB)
        );
        assert_eq!(
            constraint_variance(106, 1, STEP_WL, Some(&plan)),
            sqr(CONST_AMB_BDS)
        );
        assert_eq!(
            constraint_variance(1, 2, STEP_EWL, Some(&plan)),
            sqr(CONST_AMB_EWL)
        );
        assert_eq!(
            constraint_variance(97, 2, STEP_EWL, Some(&plan)),
            sqr(CONST_AMB)
        );
    }
}
