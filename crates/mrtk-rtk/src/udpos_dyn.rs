//! constant-acceleration kinematic state propagation — fidelity: mrtk_rtkpos.c
//! udpos dynamics lane. x = F·x, P = F·P·Fᵀ with accel coupling gated on the
//! position variance (converged-only); process noise injected into the
//! acceleration states in ENU frame rotated to ECEF (covecef).

use mrtk_core::coord::{covecef, ecef2pos};

pub const VAR_POS: f64 = 1.0;
pub const VAR_VEL: f64 = 0.01;
pub const VAR_ACC: f64 = 1e-4;

/// propagate position/velocity/acceleration states over tt seconds.
/// x/p are the full state vector/covariance (column-major, stride nx);
/// the first nine slots must be pos/vel/acc. prn = process noise spectral
/// amplitudes [enu horizontal, enu vertical] (opt.prn[3]/prn[4]);
/// thresar1 = accel-coupling variance gate (opt.thresar[1])
#[allow(clippy::too_many_arguments)]
pub fn udpos_dyn(
    x: &mut [f64],
    p: &mut [f64],
    nx: usize,
    tt: f64,
    prn3: f64,
    prn4: f64,
    thresar1: f64,
) {
    // position variance gate
    let mut var = 0.0;
    for i in 0..3 {
        var += p[i + i * nx];
    }
    var /= 3.0;
    // index reduction: first nine slots always, plus nonzero dynamic states
    let mut ix: Vec<usize> = Vec::new();
    for i in 0..nx {
        if i < 9 || (x[i] != 0.0 && p[i + i * nx] > 0.0) {
            ix.push(i);
        }
    }
    let n = ix.len();
    // build F
    let mut f = vec![0.0f64; n * n];
    for i in 0..n {
        f[i + i * n] = 1.0;
    }
    for i in 0..6.min(n) {
        f[i + (i + 3) * n] = tt;
    }
    if var < thresar1 {
        for i in 0..3.min(n) {
            f[i + (i + 6) * n] = (if tt >= 0.0 { 1.0 } else { -1.0 }) * tt * tt / 2.0;
        }
    }
    // gather x/P
    let mut xs = vec![0.0f64; n];
    let mut ps = vec![0.0f64; n * n];
    for i in 0..n {
        xs[i] = x[ix[i]];
        for j in 0..n {
            ps[i + j * n] = p[ix[i] + ix[j] * nx];
        }
    }
    // xp = F·x
    let mut xp = vec![0.0f64; n];
    for i in 0..n {
        for (k, &xk) in xs.iter().enumerate().take(n) {
            xp[i] += f[i + k * n] * xk;
        }
    }
    // P = F·P·Fᵀ
    let mut fp = vec![0.0f64; n * n];
    for i in 0..n {
        for j in 0..n {
            let mut s = 0.0;
            for k in 0..n {
                s += f[i + k * n] * ps[k + j * n];
            }
            fp[i + j * n] = s;
        }
    }
    let mut p2 = vec![0.0f64; n * n];
    for i in 0..n {
        for j in 0..n {
            let mut s = 0.0;
            for k in 0..n {
                s += fp[i + k * n] * f[j + k * n];
            }
            p2[i + j * n] = s;
        }
    }
    // scatter back
    for i in 0..n {
        x[ix[i]] = xp[i];
        for j in 0..n {
            p[ix[i] + ix[j] * nx] = p2[i + j * n];
        }
    }
    // process noise on acceleration — ENU frame rotated to ECEF
    let mut q = [0.0f64; 9];
    q[0] = prn3 * prn3 * tt.abs();
    q[4] = prn3 * prn3 * tt.abs();
    q[8] = prn4 * prn4 * tt.abs();
    let pos = ecef2pos(&[x[0], x[1], x[2]]);
    let qv = covecef(&pos, &q);
    for i in 0..3 {
        for j in 0..3 {
            p[i + 6 + (j + 6) * nx] += qv[i + j * 3];
        }
    }
}

/// initialize a state — fidelity: initx
pub fn initx(x: &mut [f64], p: &mut [f64], xi: f64, var: f64, i: usize, nx: usize) {
    x[i] = xi;
    for j in 0..nx {
        p[j + i * nx] = 0.0;
        p[i + j * nx] = 0.0;
    }
    p[i + i * nx] = var;
}
