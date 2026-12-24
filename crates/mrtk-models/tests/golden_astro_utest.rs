//! fidelity: tests/utest/t_ppp.c — eci2ecef exact matrix, sunmoonpos
//! DE405 tolerance, and tidedisp vector lanes; later direct upstream bitwise
//! nutation/tide probes are regression extensions beyond the original utest.
use mrtk_core::time::epoch2time;
use mrtk_models::astro::{eci2ecef, sunmoonpos};
use mrtk_models::tides::{tidedisp, tidedisp_solid};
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

#[test]
fn eci2ecef_nutation_arithmetic_is_bitwise() {
    /* Direct upstream oracle rows from the realtime LG290P scan, erpv=0. Row
    458 exposes the upstream forward nutation accumulation order; rows 89 and
    829 expose the upstream scaling grouping dpsi*(1E-4*AS2R). */
    let t = mrtk_core::time::Gtime {
        sec: 1796365646,
        frac: 0.0,
    };
    let (u, gmst) = eci2ecef(t, &[0.0; 3]);
    assert_eq!(u[3].to_bits(), 0x3fc719cecef56d83);
    assert_eq!(gmst.to_bits(), 0x4007baa9d2d8bad4);

    let (u89, _) = eci2ecef(
        mrtk_core::time::Gtime {
            sec: 1796365277,
            frac: 0.0,
        },
        &[0.0; 3],
    );
    assert_eq!(u89[3].to_bits(), 0x3fca7acd6d058156);
    let (u829, _) = eci2ecef(
        mrtk_core::time::Gtime {
            sec: 1796366017,
            frac: 0.0,
        },
        &[0.0; 3],
    );
    assert_eq!(u829[6].to_bits(), 0x3f6548779d5ba99b);
}

#[test]
fn utest3_tidedisp() {
    // fidelity: upstream tidedisp solid-only vector at TSKB, 1 mm tolerance
    let t = epoch2time(&[2010.0, 6.0, 7.0, 1.0, 2.0, 3.0]);
    let rr = [-3957198.431, 3310198.621, 3737713.474];
    let dp = [
        -5.28100404736967372e-2,
        7.54943087117064537e-2,
        3.63317118944082029e-2,
    ];
    let dr = tidedisp_solid(t, &rr, 1, &[0.0; 3]);
    assert_eq!(dr, dp, "upstream solid tide vector must match bitwise");

    // upstream probe oracle: tidedisp(..., solid+pole) with an empty ERP table
    // at the CLAS 239Q receiver/epoch (2019-08-27 16:00:19 UTC). Empty ERP
    // still enables the mean-pole term upstream because erp itself is nonnull.
    let t239 = epoch2time(&[2019.0, 8.0, 27.0, 16.0, 0.0, 19.0]);
    let rr239 = [-3957240.1233, 3310370.8778, 3737527.7041];
    let want = [
        7.03681441406476677e-2,
        -2.91646433975617583e-2,
        -8.99218230325569828e-2,
    ];
    let got = tidedisp(t239, &rr239, 5, &[0.0; 3], None);
    assert_eq!(
        got, want,
        "upstream solid+pole tide vector must match bitwise"
    );
}
