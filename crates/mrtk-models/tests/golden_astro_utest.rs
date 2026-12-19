//! fidelity: tests/utest/t_ppp.c utest1 — eci2ecef exact matrix, tolerance 1e-11.
use mrtk_core::time::epoch2time;
use mrtk_models::astro::eci2ecef;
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
