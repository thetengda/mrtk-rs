//! golden reproduction of upstream utest_rtk_prefit_gate.c — the innovation
//! gate's 10x relaxation: PHASE_DD=50m exceeds maxinno=30 but is accepted
//! when either phase bias is freshly initialized (P[b,b] == std[0]²).

use mrtk_io::rinex_obs::Obs;
use mrtk_rtk::rtk::{ddres_x, ib, Rtk, RtkOptions, NFREQ, NX};

fn run(var2: f64, zero_p: bool) -> usize {
    let mut opt = RtkOptions::default();
    opt.maxinno = 30.0;
    let pos = [-3961904.0, 3348994.0, 3698211.0];
    let std0 = opt.std[0];
    let mut rtk = Rtk::new(pos, opt);
    let ns = 3;
    let sat: Vec<i32> = vec![1, 2, 3];
    let iu: Vec<usize> = vec![0, 1, 2];
    let ir: Vec<usize> = vec![0, 1, 2];
    let el = [80.0f64, 50.0, 40.0];
    let mut y = vec![0.0f64; ns * 2 * NFREQ * 2];
    let mut e = vec![0.0f64; ns * 2 * 3];
    let mut azel = vec![0.0f64; ns * 2 * 2];
    let freq = vec![1.57542e9f64; ns * 2 * NFREQ];
    for i in 0..ns {
        for r in 0..2 {
            let o = i + r * ns;
            y[0 + o * NFREQ * 2] = 1.0;
            y[NFREQ + o * NFREQ * 2] = 1.0;
            azel[1 + o * 2] = el[i].to_radians();
            e[2 + o * 3] = 1.0;
        }
    }
    y[0 + iu[1] * NFREQ * 2] += 50.0; // PHASE_DD — between maxinno and 10x
    let mut x = vec![0.0f64; NX];
    x[0] = pos[0] + 10.0;
    x[1] = pos[1] + 10.0;
    x[2] = pos[2] + 10.0;
    let mut pp = vec![0.0f64; NX * NX];
    for s in &sat {
        let b = ib(*s, 0);
        pp[b + b * NX] = 1.0; // existing biases — away from std[0]²
    }
    let b2 = ib(sat[1], 0);
    pp[b2 + b2 * NX] = var2;
    if zero_p {
        pp.iter_mut().for_each(|v| *v = 0.0);
    }
    let rover_vec: Vec<Obs> = (0..ns)
        .map(|i| {
            let mut o = Obs::default();
            o.sat = sat[i];
            o
        })
        .collect();
    let rover: Vec<&Obs> = rover_vec.iter().collect();
    let base: Vec<&Obs> = rover.clone();
    let (_v, _h, _r, nv, _nb) = ddres_x(
        &mut rtk, &rover, &base, 0.0, &x, &pp, &y, &e, &azel, &freq, &sat, &iu, &ir, ns,
    );
    nv
}

#[test]
fn prefit_gate_upstream_vectors() {
    let s0sq = RtkOptions::default().std[0].powi(2);
    // freshly initialized bias (var == std[0]²): 10x gate — 50m accepted
    let fresh = run(s0sq, false);
    // converged bias: strict gate — 50m rejected (fewer rows)
    let converged = run(1.0, false);
    assert!(
        fresh > converged,
        "fresh bias must accept the 50m row: fresh={fresh} converged={converged}"
    );
    // zero covariance: P==std[0]² never true — strict gate applies
    let zeroed = run(1.0, true);
    assert_eq!(zeroed, converged, "zeroed P behaves as converged");
}
