//! MADOCA-PPP SSR measurement bias correction semantics.
//! fidelity: mrtk_ppp.c corr_meas SSR path + mrtk_madoca.c bias selection.

use mrtk_core::time::Gtime;
use mrtk_io::sigplan::obs2code;
use mrtk_nav::has::Ssr;
use mrtk_nav::mcssr::mcssr_sel_biascode;
use mrtk_nav::satpos::NavSys;

pub const CORR_NONE: i32 = 0;
pub const CORR_IGS: i32 = 1;
pub const CORR_QZS_MADOCA: i32 = 3;
pub const CORR_GAL_HAS: i32 = 4;

const CODE_NONE: u8 = 0;
const CODE_L5Q: u8 = 25;
const CODE_L5X: u8 = 26;
const SSR_INVALID_CBIAS: f64 = -81.92;
const SSR_INVALID_PBIAS: f64 = -52.4288;

/// result of the MADOCA SSR bias layer of corr_meas. Inputs are already in
/// metres; `None` means upstream zeroes the measurement and the residual/state
/// initialization paths treat it as absent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MadocaMeas {
    pub l: Option<f64>,
    pub p: Option<f64>,
    pub cbias: f64,
    pub pbias: f64,
    pub ssrcode: u8,
}

/// unpack the two ASCII suffix characters stored in RINEX-facing observation
/// slots and resolve them to the authoritative OBSCODES index.
pub fn packed_obs_code(code16: u16) -> u8 {
    if code16 == 0 {
        return 0;
    }
    let bytes = [(code16 >> 8) as u8, (code16 & 0xff) as u8];
    let Ok(label) = std::str::from_utf8(&bytes) else {
        return 0;
    };
    obs2code(label)
}

/// fidelity: MADOCA branch of corr_meas. This isolates the SSR-specific bias
/// and validity layer; antenna offsets, SNR masking and the iono-free pair are
/// caller-chain concerns outside this helper.
///
/// Upstream subtleties preserved here:
/// - a nonzero stored bias is applied even when its valid flag is zero;
/// - a zero bias drops the measurement only when the valid flag is absent;
/// - invalid sentinel values always drop the measurement;
/// - GPS L5Q falls back to L5X when the L5Q slots themselves are zero;
/// - GLONASS keeps the carrier when no phase bias exists.
pub fn corr_meas_madoca(ssr: &Ssr, sys: NavSys, code: u8, l: f64, p: f64) -> MadocaMeas {
    let mut ssrcode = mcssr_sel_biascode(sys, code);
    if sys == NavSys::Gps && ssrcode == CODE_L5Q {
        let q = (ssrcode - 1) as usize;
        if ssr.pbias[q] == 0.0 && ssr.cbias[q] == 0.0 {
            ssrcode = CODE_L5X;
        }
    }
    let pbcode = ssrcode;
    let mut pb = 0.0;
    let mut cb = 0.0;
    if pbcode != CODE_NONE {
        let k = (pbcode - 1) as usize;
        if ssr.pbias[k] != 0.0 {
            pb = ssr.pbias[k];
        }
    }
    if ssrcode != CODE_NONE {
        let k = (ssrcode - 1) as usize;
        if ssr.cbias[k] != 0.0 {
            cb = f64::from(ssr.cbias[k]);
        }
    }

    let mut p_out = if cb != 0.0 {
        Some(p + cb)
    } else if ssrcode == CODE_NONE || ssr.vcbias[(ssrcode - 1) as usize] == 0 {
        None
    } else {
        Some(p)
    };
    if cb <= SSR_INVALID_CBIAS + 0.005 {
        p_out = None;
    }

    let mut l_out = if pb != 0.0 {
        Some(l + pb)
    } else if sys != NavSys::Glo
        && (ssrcode == CODE_NONE || ssr.vpbias[(ssrcode - 1) as usize] == 0)
    {
        None
    } else {
        Some(l)
    };
    if pb <= SSR_INVALID_PBIAS + 0.00005 {
        l_out = None;
    }

    MadocaMeas {
        l: l_out,
        p: p_out,
        cbias: cb,
        pbias: pb,
        ssrcode,
    }
}

pub const CORR_BDS_B2B: i32 = 5;

/// fidelity: CORR_SOUTHPAN_PVS(7) — SouthPAN PVS DFMC L5 MT32 fast corrections
pub const CORR_SOUTHPAN_PVS: i32 = 7;

/// fidelity: corr_meas SSR branch correction-type dispatch. Upstream selects
/// the bias signal mapping per service: gal-has uses its own valid-flag-aware
/// selection, bds-b2b uses the B2b signal mapping, everything else (qzs-madoca
/// and CORR_AUTO fallback) uses the MADOCA mapping. Structurally important
/// service differences preserved here:
/// - the GPS L5Q->L5X backward-compatibility fallback is MADOCA-only;
/// - HAS/B2B broadcast no phase biases, so the carrier is never dropped for a
///   missing phase bias — the float ambiguity absorbs it (the code bias
///   remains required);
/// - PPP-B2b code biases are valid for udi[4] seconds after t0[4]; a stale or
///   absent MT3 drops the pseudorange like a missing bias.
pub fn corr_meas_ssr(
    ssr: &Ssr,
    time: Gtime,
    sys: NavSys,
    code: u8,
    l: f64,
    p: f64,
    corr: i32,
) -> MadocaMeas {
    let sysbits = match sys {
        NavSys::Gps => mrtk_nav::has::SYS_GPS,
        NavSys::Gal => mrtk_nav::has::SYS_GAL,
        NavSys::Cmp => 32, /* upstream SYS_CMP bit */
        _ => 0,
    };
    let mut ssrcode = if corr == CORR_GAL_HAS {
        mrtk_nav::has::has_sel_bias(ssr, sysbits, code, false)
    } else if corr == CORR_BDS_B2B {
        mrtk_nav::b2b::b2b_sel_biascode(sysbits, code)
    } else {
        mcssr_sel_biascode(sys, code)
    };
    if corr != CORR_GAL_HAS && corr != CORR_BDS_B2B && sys == NavSys::Gps && ssrcode == CODE_L5Q {
        let q = (ssrcode - 1) as usize;
        if ssr.pbias[q] == 0.0 && ssr.cbias[q] == 0.0 {
            ssrcode = CODE_L5X;
        }
    }
    /* HAS selects the phase-bias signal on its own valid flags (#473) */
    let pbcode = if corr == CORR_GAL_HAS {
        mrtk_nav::has::has_sel_bias(ssr, sysbits, code, true)
    } else {
        ssrcode
    };
    let mut pb = 0.0;
    let mut cb = 0.0;
    if pbcode != CODE_NONE {
        let k = (pbcode - 1) as usize;
        if ssr.pbias[k] != 0.0 {
            pb = ssr.pbias[k];
        }
    }
    if ssrcode != CODE_NONE {
        let k = (ssrcode - 1) as usize;
        if ssr.cbias[k] != 0.0 {
            cb = f64::from(ssr.cbias[k]);
        }
    }
    /* PPP-B2b code biases are valid for udi[4] (86400 s, ICD Table 6-12); an
    older or absent MT3 drops the pseudorange like a missing bias */
    if corr == CORR_BDS_B2B
        && ssrcode != CODE_NONE
        && ((ssr.t0[4].sec == 0 && ssr.t0[4].frac == 0.0) || time.timediff(&ssr.t0[4]) > ssr.udi[4])
    {
        ssrcode = CODE_NONE;
        cb = 0.0;
        pb = 0.0;
    }

    let mut p_out = if cb != 0.0 {
        Some(p + cb)
    } else if ssrcode == CODE_NONE || ssr.vcbias[(ssrcode - 1) as usize] == 0 {
        None
    } else {
        Some(p)
    };
    if cb <= SSR_INVALID_CBIAS + 0.005 {
        p_out = None;
    }

    let mut l_out = if pb != 0.0 {
        Some(l + pb)
    } else if sys != NavSys::Glo && corr != CORR_GAL_HAS && corr != CORR_BDS_B2B {
        if ssrcode == CODE_NONE || ssr.vpbias[(ssrcode - 1) as usize] == 0 {
            None
        } else {
            Some(l)
        }
    } else {
        Some(l)
    };
    if pb <= SSR_INVALID_PBIAS + 0.00005 {
        l_out = None;
    }

    MadocaMeas {
        l: l_out,
        p: p_out,
        cbias: cb,
        pbias: pb,
        ssrcode,
    }
}
