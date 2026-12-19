//! fidelity: tests/utest/t_atmos.c — ionmodel/tropmodel/tropmapf exact vectors.
use mrtk_core::time::epoch2time;
use mrtk_models::atmos::{ionmodel, nmf, tropmodel};
use std::f64::consts::PI;

const D2R: f64 = PI / 180.0;

#[test]
fn utest1_ionmodel() {
    let t1 = epoch2time(&[2007.0, 1.0, 16.0, 1.0, 0.0, 0.0]);
    let t2 = epoch2time(&[2007.0, 1.0, 16.0, 13.0, 0.0, 0.0]);
    let t3 = epoch2time(&[2007.0, 1.0, 16.0, 22.0, 0.0, 0.0]);
    let ion1 = [
        0.2e-7, -0.8e-8, -0.5e-7, 0.1e-6, 0.2e6, 0.2e6, -0.1e6, -0.1e7,
    ];
    let pos1 = [35.0 * D2R, 140.0 * D2R, 100.0];
    let pos2 = [-80.0 * D2R, -170.0 * D2R, 1000.0];
    let pos3 = [10.0 * D2R, 30.0 * D2R, 0.0];
    let azel1 = [60.0 * D2R, 75.0 * D2R];
    let azel2 = [190.0 * D2R, 3.0 * D2R];
    let azel2 = [190.0 * D2R, 3.0 * D2R];
    let azel3 = [350.0 * D2R, 60.0 * D2R];
    let azel4 = [0.0, 90.0 * D2R];
    let cases: [(mrtk_core::time::Gtime, [f64; 3], [f64; 2], f64); 8] = [
        (t1, pos1, azel1, 6.73590532099438),
        (t1, pos2, azel1, 3.56895382197387),
        (t1, pos3, azel1, 3.80716435655161),
        (t2, pos1, azel1, 5.21796954585452),
        (t3, pos1, azel1, 5.90190539264777),
        (t1, pos1, azel2, 21.6345415123632),
        (t1, pos1, azel3, 7.33844278822561),
        (t1, pos1, azel4, 6.58339711400694),
    ];
    for (t, pos, azel, exp) in cases {
        let d = ionmodel(t, &ion1, &pos, &azel);
        assert!((d - exp).abs() < 1e-8, "dion {d} vs {exp}");
    }
}

#[test]
fn utest3_tropmodel() {
    let pos1 = [35.0 * D2R, 140.0 * D2R, 100.0];
    let pos2 = [-80.0 * D2R, -170.0 * D2R, 1000.0];
    let pos3 = [-80.0 * D2R, -170.0 * D2R, 100000.0];
    let pos4 = [-80.0 * D2R, -170.0 * D2R, -200.0];
    let azel1 = [60.0 * D2R, 75.0 * D2R];
    let azel2 = [190.0 * D2R, 3.0 * D2R];
    let azel3 = [190.0 * D2R, -10.0 * D2R];
    assert!((tropmodel(&pos1, &azel1, 0.5) - 2.44799870144088).abs() < 1e-8);
    assert!((tropmodel(&pos1, &azel2, 0.5) - 45.1808916506163).abs() < 1e-8);
    assert!((tropmodel(&pos2, &azel1, 0.5) - 2.17295817298152).abs() < 1e-8);
    assert_eq!(tropmodel(&pos1, &azel3, 0.0), 0.0);
    assert_eq!(tropmodel(&pos3, &azel1, 0.0), 0.0);
    assert_eq!(tropmodel(&pos4, &azel1, 0.0), 0.0);
}

#[test]
fn utest4_nmf_tropmapf() {
    // upstream tropmapf returns dry mapf and writes wet through a pointer; the rust port
    // exposes nmf directly — assert both components against the same upstream vectors
    let t1 = epoch2time(&[2007.0, 1.0, 16.0, 6.0, 0.0, 0.0]);
    let t2 = epoch2time(&[2030.0, 12.0, 31.0, 23.0, 59.0, 59.0]);
    let pos1 = [35.0 * D2R, 140.0 * D2R, 100.0];
    let pos2 = [-80.0 * D2R, -170.0 * D2R, 1000.0];
    let pos3 = [10.0 * D2R, 30.0 * D2R, 0.0];
    let azel1 = [60.0 * D2R, 75.0 * D2R];
    let azel2 = [190.0 * D2R, 3.0 * D2R];
    let azel3 = [350.0 * D2R, 60.0 * D2R];
    let azel4 = [0.0, 90.0 * D2R];
    let cases: [(mrtk_core::time::Gtime, [f64; 3], [f64; 2], f64, f64); 7] = [
        (t1, pos1, azel1, 1.035184526466435, 1.035233787448654),
        (t1, pos1, azel3, 1.154226397147367, 1.154481126139610),
        (t1, pos1, azel4, 1.000000000000000, 1.000000000000000),
        (t2, pos1, azel1, 1.035184415128022, 1.035233787448654),
        (t1, pos2, azel1, 1.035186155749051, 1.035230548304367),
        (t1, pos3, azel1, 1.035181919429758, 1.035233200318210),
        (t1, pos1, azel2, 14.643271711748200, 16.455045694559484),
    ];
    for (t, pos, azel, ed, ew) in cases {
        let (md, mw) = nmf(t, &pos, &azel);
        assert!((md - ed).abs() < 1e-8, "mapfd {md} vs {ed}");
        assert!((mw - ew).abs() < 1e-8, "mapfw {mw} vs {ew}");
    }
}
