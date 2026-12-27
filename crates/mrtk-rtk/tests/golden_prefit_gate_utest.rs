//! golden reproduction of upstream utest_rtk_prefit_gate.c — the innovation
//! gate's 10x relaxation: PHASE_DD=50m exceeds maxinno=30 but is accepted
//! when either phase bias is freshly initialized (P[b,b] == std[0]²).
//!
//! upstream checks both the satellite-pair phase row and ssat.rejc. Rust ddres
//! does not expose vflg, but nb[0] is the exact accepted L1 phase-row count in
//! this fixed three-satellite fixture; only the perturbed satellite-1/2 row can
//! be rejected. rejc is checked directly.

use mrtk_io::rinex_obs::Obs;
use mrtk_rtk::rtk::{ddres_x, ib, Rtk, RtkOptions, NFREQ, NX};

fn run(var2: f64, zero_p: bool) -> (usize, u8) {
    let mut opt = RtkOptions::default();
    opt.maxinno = 30.0;
    let pos = [-3961904.0, 3348994.0, 3698211.0];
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
        rtk.ssat[sat[i] as usize - 1].sys = 1;
        for r in 0..2 {
            let o = i + r * ns;
            y[o * NFREQ * 2] = 1.0;
            y[NFREQ + o * NFREQ * 2] = 1.0;
            azel[1 + o * 2] = el[i].to_radians();
            e[2 + o * 3] = 1.0;
        }
    }
    y[iu[1] * NFREQ * 2] += 50.0; // PHASE_DD — between maxinno and 10x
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
    let (_v, _h, _r, _nv, nb, _vflg) = ddres_x(
        &mut rtk,
        &rover,
        &base,
        0.0,
        &x,
        Some(&pp),
        &y,
        &e,
        &azel,
        &freq,
        &sat,
        &iu,
        &ir,
        ns,
    );
    (nb[0], rtk.ssat[sat[1] as usize - 1].rejc[0])
}

#[test]
fn prefit_gate_upstream_vectors() {
    let s0sq = RtkOptions::default().std[0].powi(2);
    assert_eq!(
        run(s0sq, false),
        (2, 0),
        "new bias, predicted P: 10x gate accepts both L1 phase rows and leaves rejc clear"
    );
    assert_eq!(
        run(1.0, false),
        (1, 1),
        "existing bias: 1x gate rejects the perturbed phase row and increments rejc"
    );
    assert_eq!(
        run(s0sq, true),
        (1, 1),
        "new bias but all-zero P: strict gate rejects and increments rejc"
    );
    assert_eq!(
        run(s0sq + 5e-13, false),
        (1, 1),
        "upstream tests exact P==std[0]^2: near-miss covariance must not open the 10x gate"
    );
}
