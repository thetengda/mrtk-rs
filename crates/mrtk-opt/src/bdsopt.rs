//! fidelity: mrtk_nav.c set_bdsopt — apply the configurable BeiDou generation,
//! BDS-3 IGSO and GEO tables as one processing-options operation. The tables
//! themselves live in mrtk-nav; this crate owns the PrcOpt-shaped entry point.

use crate::types::PrcOpt;

/// fidelity: set_bdsopt. Invalid lists reset that table to upstream defaults
/// and make the composite operation fail, but later tables are still applied.
pub fn set_bdsopt(popt: &PrcOpt, warn: bool) -> bool {
    let mut stat = true;
    if mrtk_nav::bds::set_bds2prn(Some(&popt.bds2prn)) < 0 {
        if warn {
            eprintln!(
                "warning : invalid [positioning] bds2_sats = \"{}\"; all BeiDou PRN 1-18 treated as BDS-3",
                popt.bds2prn
            );
        }
        stat = false;
    }
    if mrtk_nav::bds::set_bds3igso(Some(&popt.bds3igso)) < 0 {
        if warn {
            eprintln!(
                "warning : invalid [ambiguity_resolution] bds3_igso_sats = \"{}\"; C06-C08 used",
                popt.bds3igso
            );
        }
        stat = false;
    }
    if mrtk_nav::bds::set_bdsgeo(Some(&popt.bdsgeo)) < 0 {
        if warn {
            eprintln!(
                "warning : invalid [positioning] bds_geo_sats = \"{}\"; C01-C04 used",
                popt.bdsgeo
            );
        }
        stat = false;
    }
    /* fidelity: post-2026 PRN reassignment warning — an unset generation list
    silently misclassifies both current and pre-reassignment data. */
    if warn && (popt.navsys & mrtk_nav::bds::SYS_CMP) != 0 && popt.bds2prn_set == 0 {
        eprintln!(
            "warning : BeiDou is enabled but [positioning] bds2_sats is not set, so every BeiDou PRN 1-18 is treated as BDS-3.\n          Set bds2_sats = [\"C09\", \"C10\"] for data after 2026-04-21, [\"C01-C18\"] for data before 2026-04-10,\n          or [] to silence this warning (see the BeiDou PRN Reassignment guide)."
        );
    }
    stat
}
