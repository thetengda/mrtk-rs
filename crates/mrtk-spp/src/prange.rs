//! fidelity: prange (mrtk_spp.c) — pseudorange with TGD/DCB corrections.
//! The sigplan layer resolves engine slots to observation entries (identity
//! for slot < NFREQ upstream); in the current lane obs carries per-slot code/P arrays in
//! the rtcm layout and the plan governs band presence.

use mrtk_rtcm::msm::{code2freq, sigplan_default, SigPlan, NEXOBS, NFREQ};

pub const SYS_GPS: i32 = 1;
pub const SYS_GAL: i32 = 2;
pub const SYS_GLO: i32 = 4;
pub const SYS_SBS: i32 = 8;
pub const SYS_CMP: i32 = 16;
pub const SYS_QZS: i32 = 32;
pub const SYS_IRN: i32 = 64;

pub const CLIGHT: f64 = 299792458.0;
pub const FREQ5: f64 = 1.17645e9;
pub const FREQ9: f64 = 2.492028e9;
pub const FREQ1_GLO: f64 = 1.60200e9;
pub const FREQ2_GLO: f64 = 1.24600e9;

fn sqr(x: f64) -> f64 {
    x * x
}

/// fidelity: mrtk_sigplan_resolve — identity for in-range engine slots
pub fn sigplan_resolve(f: i32) -> i32 {
    if f >= 0 && (f as usize) < NFREQ {
        f
    } else {
        -1
    }
}

/// minimal obs view for prange — fidelity: obsd_t slots
pub struct PrangeObs<'a> {
    pub sat: i32,
    pub sys: i32,
    pub code: &'a [u8; NFREQ + NEXOBS],
    pub p: &'a [f64; NFREQ + NEXOBS],
}

/// prcopt subset driving prange
pub struct PrangeOpt {
    pub ionoopt_iflc: bool,
    pub correction_qzs_clas: bool,
    pub correction_igs: bool,
}

/// fidelity: iflc_freq2_idx — data-driven second-frequency selection
fn iflc_freq2_idx(obs: &PrangeObs, opt: &PrangeOpt, freqs: &dyn Fn(u8) -> f64) -> i32 {
    if opt.ionoopt_iflc
        && opt.correction_qzs_clas
        && NFREQ >= 3
        && (obs.sys == SYS_GAL || obs.sys == SYS_SBS)
    {
        return 2;
    }
    if opt.ionoopt_iflc && opt.correction_igs && obs.p[sigplan_resolve(1) as usize] == 0.0 {
        for j in 2..NFREQ as i32 {
            let e = sigplan_resolve(j);
            if e >= 0 && obs.p[e as usize] != 0.0 && freqs(obs.code[e as usize]) != 0.0 {
                return j;
            }
        }
    }
    1
}

/// fidelity: prange — tgd values in metres (upstream gettgd returns m); glo
/// ratio uses the fixed 9/7 even when G2 is untracked
pub fn prange(
    obs: &PrangeObs,
    tgd: &[f64; 5],
    opt: &PrangeOpt,
    freq_of: &dyn Fn(u8) -> f64,
    glo_freq_of: &dyn Fn(u8) -> f64,
    var: &mut f64,
) -> f64 {
    let _ = var;
    let e1 = sigplan_resolve(0);
    if e1 < 0 {
        return 0.0;
    }
    let p1 = obs.p[e1 as usize];
    let i2 = iflc_freq2_idx(obs, opt, freq_of);
    let e2 = sigplan_resolve(i2);
    let p2 = if e2 >= 0 { obs.p[e2 as usize] } else { 0.0 };
    if p1 == 0.0 || (opt.ionoopt_iflc && p2 == 0.0) {
        return 0.0;
    }
    let code1 = obs.code[e1 as usize];
    let code2 = if e2 >= 0 { obs.code[e2 as usize] } else { 0 };
    let freq1 = if obs.sys == SYS_GLO {
        glo_freq_of(code1)
    } else {
        freq_of(code1)
    };
    let freq2 = if obs.sys == SYS_GLO {
        glo_freq_of(code2)
    } else {
        freq_of(code2)
    };
    /* NavIC L5 SPS TGD is referenced to the nominal S/L5 frequency ratio */
    let gamma = if obs.sys == SYS_IRN && !opt.ionoopt_iflc {
        sqr(FREQ9 / FREQ5)
    } else {
        sqr(freq1 / freq2)
    };
    if opt.ionoopt_iflc {
        /* dual-frequency lanes (GPS/QZS/GLO/GAL/CMP/IRN) — CMP B1I branch */
        if obs.sys == SYS_CMP {
            let b1 = if code1 == 40 {
                tgd[0]
            } else if code1 == 2 {
                /* CODE_L1P — TGD_B1Cp */
                tgd[2]
            } else {
                tgd[2] + tgd[4]
            };
            let b2 = tgd[1];
            return ((p2 - gamma * p1) - (b2 - gamma * b1)) / (1.0 - gamma);
        }
        return (p2 - gamma * p1) / (1.0 - gamma);
    }
    /* single-frequency */
    if obs.sys == SYS_GPS || obs.sys == SYS_QZS {
        return p1 - tgd[0];
    }
    if obs.sys == SYS_GLO {
        /* G1/G2 is 9/7 for every FDMA channel; the fixed ratio applies even
        when G2 is untracked */
        return p1 - tgd[0] / (sqr(FREQ1_GLO / FREQ2_GLO) - 1.0);
    }
    if obs.sys == SYS_GAL {
        return p1 - tgd[1]; /* I/NAV default BGD E1E5b — seleph lane deferred */
    }
    if obs.sys == SYS_CMP {
        let b1 = if code1 == 40 { tgd[0] } else { tgd[2] };
        return p1 - b1;
    }
    if obs.sys == SYS_IRN {
        return p1 - gamma * tgd[0];
    }
    p1
}

/// helper: default freq resolver for non-GLO systems through code2freq
pub fn default_freq_resolver(sys: i32) -> impl Fn(u8) -> f64 {
    move |code| code2freq(sys, code, 0)
}

/// fidelity helper: default sigplan for tests
pub fn default_plan() -> SigPlan {
    sigplan_default()
}
