//! golden reproduction of upstream utest_rtk_holdamb.c — the hold constraint
//! pulls the float DD toward the fixed DD; pull strength scales with the
//! variance; <=0/NaN variance falls back to 0.001.

use mrtk_rtk::holdamb::holdamb_core;

fn run(varholdamb: f64) -> f64 {
    let nx = 12;
    let mut x = vec![0.0f64; nx];
    let mut p = vec![0.0f64; nx * nx];
    // three GPS sats, bias states at slots 9/10/11, float ambiguities 10.0
    let b = [9usize, 10, 11];
    let mut xa = vec![0.0f64; nx];
    for &bi in &b {
        x[bi] = 10.0;
        p[bi + bi * nx] = 1.0;
        xa[bi] = 10.0;
    }
    xa[b[1]] = 9.0; // fixed DD(1-2)=1 cycle; float DD=0
    holdamb_core(&mut x, &mut p, nx, &xa, &b, varholdamb);
    x[b[0]] - x[b[1]]
}

#[test]
fn holdamb_upstream_vectors() {
    let tight = run(0.001);
    let loose = run(1.0);
    assert!(
        tight > 0.99 && tight <= 1.0,
        "variance 0.001 pulls DD close to fixed: {tight}"
    );
    assert!(
        loose > 0.1 && loose < tight - 0.1,
        "variance 1.0 pulls less: {loose} vs {tight}"
    );
    assert!(
        (run(0.0) - tight).abs() < 1e-12,
        "variance 0 falls back to 0.001"
    );
    assert!(
        (run(-0.5) - tight).abs() < 1e-12,
        "negative variance falls back"
    );
    assert!(
        (run(f64::NAN) - tight).abs() < 1e-12,
        "NaN variance falls back"
    );
}
