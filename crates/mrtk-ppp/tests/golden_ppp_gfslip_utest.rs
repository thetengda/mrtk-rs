//! fidelity: src/pos/mrtk_ppp.c detslp_gf — fixed-threshold geometry-free
//! jump detection. In particular, upstream does not learn or extrapolate a
//! steady GF rate across long gaps.

use mrtk_ppp::ppp::{ppp_gfslip, PppSsat};

#[test]
fn upstream_fixed_threshold_has_no_rate_learning() {
    let mut ssat = PppSsat::default();

    assert!(!ppp_gfslip(&mut ssat, 1, 1.0, 0.05));
    assert!(ppp_gfslip(&mut ssat, 1, 1.10, 0.05));
    assert!(
        ppp_gfslip(&mut ssat, 1, 1.20, 0.05),
        "a repeated 0.10 m jump still exceeds the fixed threshold; no rate is learned"
    );
    assert!(ppp_gfslip(&mut ssat, 1, 1.32, 0.05));
    assert!(!ppp_gfslip(&mut ssat, 1, 1.36, 0.05));
}

#[test]
fn upstream_threshold_is_strict_and_per_frequency() {
    let mut ssat = PppSsat::default();

    assert!(!ppp_gfslip(&mut ssat, 1, 2.0, 0.05));
    assert!(
        !ppp_gfslip(&mut ssat, 1, 2.05, 0.05),
        "exactly thresslip is not a slip: upstream uses fabs(g1-g0)>thresslip"
    );
    assert!(ppp_gfslip(&mut ssat, 1, 2.100001, 0.05));
    assert_eq!(ssat.gf[0], 0.0, "upstream stores the pair in gf[f]");
}
