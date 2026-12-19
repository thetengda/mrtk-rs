//! fidelity: tests/utest/t_satantpco.c — synthetic-frame PCO math: slot placement,
//! LOS sign, iono-free cancellation, missing-reference dropouts.
use mrtk_core::time::Gtime;
use mrtk_io::sigplan::{obs2code, SigPlan, SYS_GPS};
use mrtk_models::antenna::Pcv;
use mrtk_models::satant::{satantoff, satantpco};

const NFREQPCV: usize = 12;
const FREQ1: f64 = 1.57542e9;
const FREQ2: f64 = 1.22760e9;

fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(v: &[f64; 3]) -> f64 {
    dot(v, v).sqrt()
}

#[test]
fn satantpco_vectors() {
    let com_x = 26500000.0;
    let tol = 1e-7;
    let c1 = FREQ1 * FREQ1 / (FREQ1 * FREQ1 - FREQ2 * FREQ2);
    let c2 = 1.0 - c1;
    let los = [1.0, 0.0, 0.0];
    let updated_los = [0.6, 0.8, 0.0];
    let t = Gtime::gpst(2400, 300000.0);
    let xyz_com = [com_x, 0.0, 0.0];

    let mut pcv = Pcv::default();
    pcv.off[0][2] = 1.18575;
    pcv.off[1][2] = 0.68161;
    pcv.off[2][2] = 0.45;
    let plan = SigPlan::default_layout();

    // reference: the IF-APC correction satposs applies (upstream asserts rs = com - ref)
    let refv = c1 * pcv.off[0][2] + c2 * pcv.off[1][2];
    // verify my satantoff produces exactly that correction along -x (ez is nadir)
    let dant = satantoff(t, &xyz_com, SYS_GPS, &pcv, Some(&plan));
    assert!(
        (dant[0] + refv).abs() < tol,
        "satantoff x = -ref: {} vs {}",
        dant[0],
        -refv
    );
    assert!(dant[1].abs() < tol && dant[2].abs() < tol);
    let rs_apc = [com_x + dant[0], dant[1], dant[2]];

    let codes = [obs2code("1C"), obs2code("2W"), obs2code("5Q")];
    let p = [20000000.0; 3];
    let l = [100000000.0; 3];
    let mut pco = [[0.0; 3]; NFREQPCV];
    satantpco(
        t,
        &rs_apc,
        &xyz_com,
        SYS_GPS,
        &pcv,
        true,
        &codes,
        &p,
        &l,
        Some(&plan),
        &mut pco,
    );

    let mut d = [0.0; 3];
    for i in 0..3 {
        d[i] = dot(&los, &pco[i]);
        assert!(
            (d[i] - (refv - pcv.off[i][2])).abs() < tol,
            "slot {i} los projection"
        );
        // fidelity: rotating the los changes the projection by exactly its x scale —
        // the correction is purely along x in this frame
        assert!(
            (dot(&updated_los, &pco[i]) - updated_los[0] * d[i]).abs() < tol,
            "slot {i} rotated"
        );
    }
    assert!(d[0] > 0.0 && d[1] > d[0], "ordering");
    // iono-free combination of the residuals cancels exactly
    assert!((c1 * d[0] + c2 * d[1]).abs() < tol, "IF cancellation");

    // a non-plan code in slot 2 (1C maps to slot 0 ≠ idx2) leaves slot 2 empty
    let mut pco2 = [[0.0; 3]; NFREQPCV];
    let codes_bad = [obs2code("1C"), obs2code("2W"), obs2code("1C")];
    satantpco(
        t,
        &rs_apc,
        &xyz_com,
        SYS_GPS,
        &pcv,
        true,
        &codes_bad,
        &p,
        &l,
        Some(&plan),
        &mut pco2,
    );
    assert!(
        norm(&pco2[2]) == 0.0 && norm(&pco2[0]) > 0.0,
        "mismatched slot dropped"
    );

    // zero reference PCO of slot 2 drops it
    let mut pcv_z = pcv.clone();
    pcv_z.off[2][2] = 0.0;
    let mut pco3 = [[0.0; 3]; NFREQPCV];
    satantpco(
        t,
        &rs_apc,
        &xyz_com,
        SYS_GPS,
        &pcv_z,
        true,
        &codes,
        &p,
        &l,
        Some(&plan),
        &mut pco3,
    );
    assert!(norm(&pco3[2]) == 0.0, "zero slot pcv dropped");

    // zero reference slot 1 kills everything (missing reference guard)
    let mut pcv_z2 = pcv.clone();
    pcv_z2.off[1][2] = 0.0;
    let mut pco4 = [[0.0; 3]; NFREQPCV];
    satantpco(
        t,
        &rs_apc,
        &xyz_com,
        SYS_GPS,
        &pcv_z2,
        true,
        &codes,
        &p,
        &l,
        Some(&plan),
        &mut pco4,
    );
    assert!(
        pco4.iter().all(|v| norm(v) == 0.0),
        "missing reference aborts"
    );
}
