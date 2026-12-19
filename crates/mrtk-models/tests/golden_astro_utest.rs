//! fidelity: tests/utest/t_ppp.c utest1 — eci2ecef exact matrix, tolerance 1e-11.
use mrtk_core::time::epoch2time;
use mrtk_models::astro::{eci2ecef, sunmoonpos};
use std::f64::consts::PI;

#[test]
fn utest1_eci2ecef_matrix() {
    const D2R: f64 = PI / 180.0;
    let t = epoch2time(&[1999.0, 3.0, 4.0, 0.0, 0.0, 0.0]);
    let erpv = [0.06740 * D2R / 3600.0, 0.24713 * D2R / 3600.0, 0.649232];
    let (u, _gmst) = eci2ecef(t, &erpv);
    // upstream compares U[i+j*3] against U1[j+i*3] — transpose-equivalent layout
    #[rustfmt::skip]
    let u1 = [
        -0.947378027425279, 0.320116956820115, -8.43090456427539e-005,
        -0.32011695222455, -0.947378030590727, -6.36592598714651e-005,
        -0.00010025094616549, -3.33206293083182e-005, 0.999999994419742,
    ];
    for i in 0..3 {
        for j in 0..3 {
            let got = u[i + j * 3];
            let exp = u1[j + i * 3];
            assert!((got - exp).abs() < 1e-11, "U[{i},{j}] {got} vs {exp}");
        }
    }
}

#[test]
fn utest2_sunmoonpos() {
    // fidelity: upstream de405 reference positions, 3% relative tolerance
    let t = epoch2time(&[2010.0, 12.0, 31.0, 8.0, 9.0, 10.0]);
    let erpv = [0.0; 3];
    let (rsun, rmoon, _) = sunmoonpos(t, &erpv);
    let rs = [70842740307.0837, 115293403265.153, -57704700666.9715];
    let rm = [350588081.147922, 29854134.6432052, -136870369.169738];
    for i in 0..3 {
        assert!(((rsun[i] - rs[i]) / rsun[i]).abs() < 0.03, "sun[{i}]");
        assert!(((rmoon[i] - rm[i]) / rmoon[i]).abs() < 0.03, "moon[{i}]");
    }
}
