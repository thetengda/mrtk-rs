//! MADOCA-PPP SSR measurement bias correction semantics.
//! fidelity: mrtk_ppp.c corr_meas SSR path + mrtk_madoca.c bias selection.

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
