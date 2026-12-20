//! golden reproduction of upstream utest_ppp_ar_wavelength.c — per-slot
//! wavelength: observed code wins over the plan; absent observations fall
//! back to the plan band.

use mrtk_io::rinex_obs::Obs;
use mrtk_io::sigplan::obs2code;
use mrtk_ppp::ar::get_wavelength;

const CLIGHT: f64 = 299_792_458.0;

#[test]
fn wavelength_upstream_vectors() {
    let mut o = Obs::default();
    o.sat = 2;
    o.code[0] = obs2code("1C") as u16;
    o.code[1] = obs2code("5Q") as u16;
    let obs: Vec<&Obs> = vec![&o];
    let mut lam = [0.0f64; 3];
    get_wavelength(2, &obs, &mut lam);
    assert!((lam[0] - CLIGHT / 1.57542e9).abs() < 1e-12, "observed L1");
    assert!(
        (lam[1] - CLIGHT / 1.17645e9).abs() < 1e-12,
        "observed L5Q wins over plan slot1=L2"
    );
    // slot2 unobserved -> plan band L5 (GPS default idx2=L5)
    assert!(
        (lam[2] - CLIGHT / 1.17645e9).abs() < 1e-12,
        "plan fallback slot2"
    );

    // clear slot1 -> plan fallback L2
    let mut o2 = Obs::default();
    o2.sat = 2;
    o2.code[0] = obs2code("1C") as u16;
    let obs2: Vec<&Obs> = vec![&o2];
    let mut lam2 = [0.0f64; 3];
    get_wavelength(2, &obs2, &mut lam2);
    assert!(
        (lam2[1] - CLIGHT / 1.22760e9).abs() < 1e-12,
        "unobserved slot1 -> plan L2"
    );

    // satellite not observed at all -> plan fallback
    let empty: Vec<&Obs> = vec![];
    let mut lam3 = [0.0f64; 3];
    get_wavelength(2, &empty, &mut lam3);
    assert!(
        (lam3[1] - CLIGHT / 1.22760e9).abs() < 1e-12,
        "sat absent -> plan L2"
    );
}
