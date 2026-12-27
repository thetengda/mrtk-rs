//! golden reproduction of upstream utest_rtk_innovation.c — innovation gate
//! semantics in ddres: rows exceeding maxinno (phase) / maxinno_code (code)
//! are rejected; maxinno_code<0 falls back to maxinno, and a zero threshold
//! disables only its own observation-type gate.
//!
//! The upstream oracle checks the satellite-pair flags directly. Rust ddres
//! does not expose vflg; with three satellites and one populated frequency the
//! same assertions are exact row-count assertions: two phase rows plus two
//! code rows exist before rejection, and only the perturbed satellite-1/2 row
//! of each type can disappear.

use mrtk_io::rinex_obs::Obs;
use mrtk_rtk::rtk::{ddres_x, ib, Rtk, RtkOptions, NFREQ, NX};

fn nv_for(maxinno: f64, maxinno_code: f64, phase_dd: f64, code_dd: f64) -> (usize, Rtk) {
    let mut opt = RtkOptions::default();
    opt.maxinno = maxinno;
    opt.maxinno_code = maxinno_code;
    let pos = [-3961904.0, 3348994.0, 3698211.0];
    let mut rtk = Rtk::new(pos, opt);
    let ns = 3;
    let sat = [1i32, 2, 3];
    let iu = [0usize, 1, 2];
    let ir = [0usize, 1, 2];
    let el = [80.0f64, 50.0, 40.0];
    let mut y = vec![0.0f64; ns * 2 * NFREQ * 2];
    let mut e = vec![0.0f64; ns * 2 * 3];
    let mut azel = vec![0.0f64; ns * 2 * 2];
    let freq = vec![1.57542e9f64; ns * 2 * NFREQ];
    for (i, &s) in sat.iter().enumerate() {
        rtk.ssat[s as usize - 1].sys = 1;
        for r in 0..2 {
            let o = i + r * ns;
            y[o * NFREQ * 2] = 1.0;
            y[NFREQ + o * NFREQ * 2] = 1.0;
            azel[1 + o * 2] = el[i].to_radians();
            e[2 + o * 3] = 1.0;
        }
    }
    y[iu[1] * NFREQ * 2] += phase_dd;
    y[NFREQ + iu[1] * NFREQ * 2] += code_dd;

    let mut x = vec![0.0f64; NX];
    x[0] = pos[0] + 10.0;
    x[1] = pos[1] + 10.0;
    x[2] = pos[2] + 10.0;
    let mut p = vec![0.0f64; NX * NX];
    for &s in &sat {
        let b = ib(s, 0);
        p[b + b * NX] = 1.0; // existing biases: no upstream 10x relaxation
    }

    let rover_vec: Vec<Obs> = sat
        .iter()
        .map(|&s| Obs {
            sat: s,
            ..Default::default()
        })
        .collect();
    let rover: Vec<&Obs> = rover_vec.iter().collect();
    let base: Vec<&Obs> = rover.clone();
    let (_v, _h, _r, nv, _nb, _vflg) = ddres_x(
        &mut rtk,
        &rover,
        &base,
        0.0,
        &x,
        Some(&p),
        &y,
        &e,
        &azel,
        &freq,
        &sat,
        &iu,
        &ir,
        ns,
    );
    (nv, rtk)
}

fn check(
    name: &str,
    maxinno: f64,
    maxinno_code: f64,
    phase_dd: f64,
    code_dd: f64,
    phase: bool,
    code: bool,
) {
    let expected = 2 + usize::from(phase) + usize::from(code);
    let (got, _rtk) = nv_for(maxinno, maxinno_code, phase_dd, code_dd);
    assert_eq!(
        got, expected,
        "{name}: rows {got}, expected {expected} (phase_row={phase} code_row={code})"
    );
}

#[test]
fn rejected_residual_remains_visible_in_ssat_like_upstream() {
    let (_nv, rtk) = nv_for(30.0, -1.0, 50.0, 0.0);
    assert_eq!(
        rtk.ssat[1].resc[0], -50.0,
        "upstream ddres stores the non-reference residual before the innovation gate"
    );
}

#[test]
fn innovation_upstream_vectors() {
    check(
        "unset code, 30m: 50m code rejected",
        30.0,
        -1.0,
        0.0,
        50.0,
        true,
        false,
    );
    check(
        "unset code, 1m: 5m code rejected",
        1.0,
        -1.0,
        0.0,
        5.0,
        true,
        false,
    );
    check(
        "phase 1m, code 10m: 5m code kept",
        1.0,
        10.0,
        0.0,
        5.0,
        true,
        true,
    );
    check(
        "phase 1m, code 10m: 5m phase rejected",
        1.0,
        10.0,
        5.0,
        0.0,
        false,
        true,
    );
    check(
        "phase 1m, code 10m: 50m code rejected",
        1.0,
        10.0,
        0.0,
        50.0,
        true,
        false,
    );
    check(
        "phase 0, code 10m: 50m code still rejected",
        0.0,
        10.0,
        50.0,
        50.0,
        true,
        false,
    );
    check(
        "phase 30m, code 0: 500m code kept",
        30.0,
        0.0,
        0.0,
        500.0,
        true,
        true,
    );
    check(
        "phase 30m, code 0: 50m phase still rejected",
        30.0,
        0.0,
        50.0,
        0.0,
        false,
        true,
    );
    check(
        "phase 0, code unset: no test",
        0.0,
        -1.0,
        500.0,
        500.0,
        true,
        true,
    );
}
