//! correction-source resolution and validation — fidelity: src/pos/mrtk_opt.c
//! resolve_correction, including CORR_AUTO inference and the mode/correction
//! validity matrix.

use crate::types::PrcOpt;
use mrtk_io::sigplan::{Band, SYS_GAL, SYS_GPS};

pub const CORR_AUTO: i32 = -1;
pub const CORR_NONE: i32 = 0;
pub const CORR_IGS: i32 = 1;
pub const CORR_IGS_RTS: i32 = 2;
pub const CORR_QZS_MADOCA: i32 = 3;
pub const CORR_GAL_HAS: i32 = 4;
pub const CORR_BDS_B2B: i32 = 5;
pub const CORR_QZS_CLAS: i32 = 6;
pub const CORR_SOUTHPAN_PVS: i32 = 7;

pub const PMODE_PPP_KINEMA: i32 = 6;
pub const PMODE_PPP_STATIC: i32 = 7;
pub const PMODE_PPP_FIXED: i32 = 8;
pub const PMODE_PPP_RTK: i32 = 9;
pub const PMODE_VRS_RTK: i32 = 12;

const EPHOPT_PREC: i32 = 1;
const EPHOPT_SSRAPC: i32 = 3;
const EPHOPT_SSRCOM: i32 = 4;
const IONOOPT_EST: i32 = 4;
const ARMODE_CONT: i32 = 1;

fn corr_name(corr: i32) -> &'static str {
    match corr {
        CORR_AUTO => "auto",
        CORR_NONE => "none",
        CORR_IGS => "igs",
        CORR_IGS_RTS => "igs-rts",
        CORR_QZS_MADOCA => "qzs-madoca",
        CORR_GAL_HAS => "gal-has",
        CORR_BDS_B2B => "bds-b2b",
        CORR_QZS_CLAS => "qzs-clas",
        CORR_SOUTHPAN_PVS => "southpan-pvs",
        _ => "?",
    }
}

fn mode_name(mode: i32) -> &'static str {
    match mode {
        0 => "single",
        1 => "dgps",
        2 => "kinematic",
        3 => "static",
        4 => "movingbase",
        5 => "fixed",
        6 => "ppp-kine",
        7 => "ppp-static",
        8 => "ppp-fixed",
        9 => "ppp-rtk",
        10 => "ssr2osr",
        11 => "ssr2osr-fixed",
        12 => "vrs-rtk",
        _ => "?",
    }
}

/// fidelity: pvs_signals_ok — sigcfg takes precedence when explicitly supplied,
/// otherwise the legacy pppsig pair selector is authoritative.
fn pvs_signals_ok(opt: &PrcOpt, sys: u32, idx: usize, pppsig: i32, b1: Band, b2: Band) -> bool {
    let c = &opt.sigcfg[idx];
    if opt.navsys as u32 & sys == 0 {
        return true;
    }
    if opt.sigcfg_set != 0 && c.nsig > 0 {
        return c.nsig >= 2 && c.sig[0].band == b1 && c.sig[1].band == b2;
    }
    opt.pppsig[idx] == pppsig
}

/// Resolve `correction=auto` and validate the resulting `(mode, correction)`
/// pair. Returns upstream's error text without the CLI's `error : ` prefix.
pub fn resolve_correction(opt: &mut PrcOpt) -> Result<(), String> {
    let m = opt.mode;
    if opt.correction == CORR_AUTO {
        opt.correction = if m == PMODE_PPP_RTK || m == PMODE_VRS_RTK {
            CORR_QZS_CLAS
        } else if (PMODE_PPP_KINEMA..=PMODE_PPP_FIXED).contains(&m) {
            /* fidelity: igs-rts is never inferred; brdc+ssrapc is shared with
            qzs-madoca and therefore ambiguous without an explicit source. */
            if opt.sateph == EPHOPT_PREC {
                CORR_IGS
            } else {
                CORR_QZS_MADOCA
            }
        } else {
            CORR_NONE
        };
    }

    match m {
        PMODE_PPP_KINEMA | PMODE_PPP_STATIC | PMODE_PPP_FIXED => {
            if !matches!(
                opt.correction,
                CORR_IGS
                    | CORR_QZS_MADOCA
                    | CORR_IGS_RTS
                    | CORR_GAL_HAS
                    | CORR_BDS_B2B
                    | CORR_SOUTHPAN_PVS
            ) {
                return Err(format!(
                    "invalid correction={} for mode={} (use igs, igs-rts, qzs-madoca, gal-has, bds-b2b or southpan-pvs)",
                    corr_name(opt.correction),
                    mode_name(m)
                ));
            }
            if matches!(
                opt.correction,
                CORR_IGS_RTS | CORR_GAL_HAS | CORR_BDS_B2B | CORR_SOUTHPAN_PVS
            ) && opt.sateph != EPHOPT_SSRAPC
                && opt.sateph != EPHOPT_SSRCOM
            {
                return Err(format!(
                    "correction={} requires satellite_ephemeris=brdc+ssrapc or brdc+ssrcom (got {})",
                    corr_name(opt.correction),
                    opt.sateph
                ));
            }
            if opt.correction == CORR_SOUTHPAN_PVS && opt.sateph != EPHOPT_SSRAPC {
                return Err(
                    "correction=southpan-pvs requires satellite_ephemeris=brdc+ssrapc".into(),
                );
            }
            if opt.correction == CORR_SOUTHPAN_PVS && opt.nf < 2 {
                return Err(
                    "correction=southpan-pvs requires two frequencies (frequency = \"l1+2\")"
                        .into(),
                );
            }
            if opt.correction == CORR_SOUTHPAN_PVS && opt.modear >= ARMODE_CONT {
                return Err(
                    "correction=southpan-pvs supports float PPP only (ambiguity_resolution off)"
                        .into(),
                );
            }
            if opt.correction == CORR_SOUTHPAN_PVS
                && (!pvs_signals_ok(opt, SYS_GPS, 0, 1, Band::GpsL1, Band::GpsL5)
                    || !pvs_signals_ok(opt, SYS_GAL, 2, 0, Band::GalE1, Band::GalE5a))
            {
                return Err(
                    "correction=southpan-pvs needs GPS L1/L5 and Galileo E1/E5a ([signals] gps = \"L1/L5\", galileo = \"E1/E5a\")"
                        .into(),
                );
            }
            if opt.correction == CORR_IGS && opt.modear >= ARMODE_CONT && opt.ionoopt != IONOOPT_EST
            {
                return Err(
                    "correction=igs with ambiguity_resolution requires ionosphere=est-stec (uncombined)".into(),
                );
            }
        }
        PMODE_PPP_RTK | PMODE_VRS_RTK => {
            if opt.correction != CORR_QZS_CLAS {
                return Err(format!(
                    "invalid correction={} for mode={} (use qzs-clas)",
                    corr_name(opt.correction),
                    mode_name(m)
                ));
            }
        }
        _ => {
            if opt.correction != CORR_NONE {
                return Err(format!(
                    "invalid correction={} for mode={} (use none)",
                    corr_name(opt.correction),
                    mode_name(m)
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_correction_rejects_none_for_ppp() {
        let mut opt = PrcOpt::default();
        opt.mode = PMODE_PPP_KINEMA;
        opt.correction = CORR_NONE;
        assert_eq!(
            resolve_correction(&mut opt).unwrap_err(),
            "invalid correction=none for mode=ppp-kine (use igs, igs-rts, qzs-madoca, gal-has, bds-b2b or southpan-pvs)"
        );
    }

    #[test]
    fn resolve_correction_infers_upstream_sources() {
        let mut opt = PrcOpt::default();
        opt.mode = PMODE_PPP_STATIC;
        opt.sateph = EPHOPT_PREC;
        opt.ionoopt = IONOOPT_EST;
        opt.correction = CORR_AUTO;
        resolve_correction(&mut opt).unwrap();
        assert_eq!(opt.correction, CORR_IGS);

        opt.sateph = 0;
        opt.correction = CORR_AUTO;
        resolve_correction(&mut opt).unwrap();
        assert_eq!(opt.correction, CORR_QZS_MADOCA);

        opt.mode = PMODE_VRS_RTK;
        opt.correction = CORR_AUTO;
        resolve_correction(&mut opt).unwrap();
        assert_eq!(opt.correction, CORR_QZS_CLAS);
    }
}
