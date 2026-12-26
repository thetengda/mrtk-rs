//! fidelity: tests/utest/t_ppp_varerr.c — semi-codeless P(Y) code weighting (#616).
//! upstream tests variance ratios, making elevation/model constants cancel exactly.
use mrtk_nav::satpos::NavSys;
use mrtk_ppp::ppp::{ppp_varerr, PppOptions, IONOOPT_EST, IONOOPT_IFLC};

fn ratio(sys: NavSys, idx: usize, is_phase: bool, code_attr: u8, ionoopt: i32, fact: f64) -> f64 {
    let el = 30.0f64.to_radians();
    let mut a = PppOptions::default();
    let mut b = PppOptions::default();
    a.ionoopt = ionoopt;
    b.ionoopt = ionoopt;
    b.semicodeless_fact = fact;
    ppp_varerr(sys, el, idx, is_phase, code_attr, &b)
        / ppp_varerr(sys, el, idx, is_phase, code_attr, &a)
}

#[test]
fn semicodeless_fact_ratios() {
    assert_eq!(PppOptions::default().semicodeless_fact, 1.0);
    let tol = 1e-12;
    // GPS P(Y) semi-codeless codes on L1/L2: sigma x1.5 -> variance x2.25, phase unchanged.
    // upstream CODE_L1P/L1Y/L1W/L2P/L2Y/L2W/L2D map to rinex attribute chars P/Y/W/D.
    for (idx, attr) in [
        (0usize, b'P'),
        (0, b'Y'),
        (0, b'W'),
        (1, b'P'),
        (1, b'Y'),
        (1, b'W'),
        (1, b'D'),
    ] {
        assert!(
            (ratio(NavSys::Gps, idx, false, attr, IONOOPT_EST, 1.5) - 2.25).abs() < tol,
            "code {} attr {}",
            idx,
            attr
        );
        assert!((ratio(NavSys::Gps, idx, true, attr, IONOOPT_EST, 1.5) - 1.0).abs() < tol);
    }
    // other GPS codes unaffected
    assert!((ratio(NavSys::Gps, 0, false, b'C', IONOOPT_EST, 1.5) - 1.0).abs() < tol);
    assert!((ratio(NavSys::Gps, 1, false, b'L', IONOOPT_EST, 1.5) - 1.0).abs() < tol);
    assert!((ratio(NavSys::Gps, 1, false, b'X', IONOOPT_EST, 1.5) - 1.0).abs() < tol);
    // other systems: GLONASS P is an open code sharing the P attribute
    assert!((ratio(NavSys::Glo, 0, false, b'P', IONOOPT_EST, 1.5) - 1.0).abs() < tol);
    assert!((ratio(NavSys::Glo, 1, false, b'P', IONOOPT_EST, 1.5) - 1.0).abs() < tol);
    assert!((ratio(NavSys::Gal, 1, false, b'Q', IONOOPT_EST, 1.5) - 1.0).abs() < tol);
    assert!((ratio(NavSys::Qzs, 1, false, b'L', IONOOPT_EST, 1.5) - 1.0).abs() < tol);
    // iono-free model: upstream does not apply the semi-codeless factor inside IFLC
    assert!((ratio(NavSys::Gps, 0, false, b'W', IONOOPT_IFLC, 1.5) - 1.0).abs() < tol);
    assert!((ratio(NavSys::Gps, 1, false, b'W', IONOOPT_IFLC, 1.5) - 1.0).abs() < tol);
}
