//! golden reproduction of upstream utest_rtk_dynamic_state.c — constant-
//! acceleration prediction: x = F·x with accel coupling, process noise on acc.

use mrtk_rtk::udpos_dyn::{initx, udpos_dyn};

#[test]
fn dynamic_state_upstream_vector() {
    // state layout: 0-2 pos, 3-5 vel, 6-8 acc, then ambiguity states
    let nx = 12;
    let mut x = vec![0.0f64; nx];
    let mut p = vec![0.0f64; nx * nx];
    let seed = [-3961904.0, 3348994.0, 3698211.0, 0.0, 0.0, -3.0];
    // first-epoch init (upstream udpos at tt=0 seeds from sol.rr)
    for i in 0..6 {
        let var = if i < 3 { 1.0 } else { 0.01 };
        initx(&mut x, &mut p, seed[i], var, i, nx);
    }
    let acc = [2.0, -1.0, 0.5];
    let ambiguity = [11.0, -17.0, 23.0];
    let mut bias = [0usize; 3];
    for i in 0..3 {
        // stand-in for a successful first measurement update: low position var
        p[i + i * nx] = 1.0;
        x[i + 6] = acc[i];
        p[i + 6 + (i + 6) * nx] = 1.0;
        bias[i] = 9 + i;
        initx(&mut x, &mut p, ambiguity[i], 1.0, bias[i], nx);
    }
    // propagate 2s — thresar1=10 gates the accel coupling on (var=1.0<10)
    udpos_dyn(&mut x, &mut p, nx, 2.0, 0.01, 0.01, 10.0);
    let expected_delta = [4.0, -2.0, -5.0];
    let expected_velocity = [4.0, -2.0, -2.0];
    for i in 0..3 {
        assert!(
            (x[i] - seed[i] - expected_delta[i]).abs() <= 1e-9,
            "position increment axis {i}: got {}",
            x[i] - seed[i]
        );
        assert!(
            (x[i + 3] - expected_velocity[i]).abs() <= 1e-9,
            "velocity axis {i}: got {}",
            x[i + 3]
        );
        assert!((x[i + 6] - acc[i]).abs() <= 1e-9, "acceleration axis {i}");
        assert!(
            (x[bias[i]] - ambiguity[i]).abs() <= 1e-9,
            "ambiguity {i} must not be touched by the motion model"
        );
    }
}
