//! filter time-update chain.
//!
//! fidelity: mrtk_ppp_rtk.c udpos_ppp — position/velocity/acceleration random
//! propagation with ionosphere time-constant decay coupling the position,
//! ionosphere and bias covariance blocks. non-dynamics kinematic lane resets
//! position from the single-solution each epoch only at initialization.

use crate::state::{initx, StateLayout};

pub const VAR_POS: f64 = 60.0 * 60.0;
pub const VAR_VEL: f64 = 10.0 * 10.0;
pub const VAR_ACC: f64 = 10.0 * 10.0;

fn matmul_nn(a: &[f64], b: &[f64], n: usize, m: usize, k: usize, alpha: f64) -> Vec<f64> {
    // C(n,m) = alpha * A(n,k) * B(k,m), row-major
    let mut c = vec![0.0; n * m];
    for i in 0..n {
        for j in 0..m {
            let mut s = 0.0;
            for l in 0..k {
                s += a[i + l * n] * b[l + j * k]; // upstream mat() is column-major
            }
            c[i + j * n] = alpha * s;
        }
    }
    c
}

/// fidelity: udpos_ppp — returns true when the position states are fresh this
/// epoch (initialization/large-variance reset), false when propagated
pub fn udpos(
    x: &mut [f64],
    p: &mut [f64],
    layout: &StateLayout,
    sol_rr: &[f64; 6],
    tt: f64,
    dynamics: bool,
    stats_tconstiono: f64,
) -> bool {
    let nx = layout.nx();
    // initialization — position states zero
    if x[0].abs() < 1e-12 && x[1].abs() < 1e-12 && x[2].abs() < 1e-12 {
        for (i, &rr) in sol_rr.iter().take(3).enumerate() {
            initx(x, p, nx, rr, VAR_POS, i);
        }
        if dynamics {
            for (i, &rr) in sol_rr.iter().enumerate().take(6).skip(3) {
                initx(x, p, nx, rr, VAR_VEL, i);
            }
            for i in 6..9 {
                initx(x, p, nx, 1e-6, VAR_ACC, i);
            }
        }
        return true;
    }
    // large-variance reset
    let mut var = 0.0;
    for i in 0..3 {
        var += p[i + i * nx];
    }
    var /= 3.0;
    if var > VAR_POS {
        for (i, &rr) in sol_rr.iter().take(3).enumerate() {
            initx(x, p, nx, rr, VAR_POS, i);
        }
        for (i, &rr) in sol_rr.iter().enumerate().take(6.min(nx)).skip(3) {
            initx(x, p, nx, rr, VAR_VEL, i);
        }
        for i in 6..9.min(nx) {
            initx(x, p, nx, 1e-6, VAR_ACC, i);
        }
        return true;
    }
    if layout.ni == 0 {
        return false; // no iono coupling — kinematic lane handled by caller
    }
    // fidelity: ionosphere-estimation lane — blockwise F·P·F' propagation with
    // the ionosphere decay factor ki applied to the iono block and cross-blocks
    let na = layout.np;
    let ni = layout.ni;
    let nb = nx - na - ni;
    let ki = if stats_tconstiono > 0.0 {
        (-tt / stats_tconstiono).exp()
    } else {
        1.0
    };
    // transition matrix over position block
    let mut fx = vec![0.0; na * na];
    for i in 0..na {
        fx[i + i * na] = 1.0;
    }
    if dynamics {
        for i in 0..6.min(na - 3) {
            fx[i + (i + 3) * na] = tt;
        }
        for i in 0..3 {
            fx[i + (i + 6) * na] = tt * tt / 2.0;
        }
    }
    // state propagation x_pos = Fx·x_pos ; x_iono *= ki
    let xp: Vec<f64> = matmul_nn(&fx, &x[..na], na, 1, na, 1.0);
    x[..na].copy_from_slice(&xp);
    for i in 0..ni {
        x[na + i] *= ki;
    }
    // Pxx' = Fx·Pxx·Fx'
    let pxx: Vec<f64> = (0..na * na)
        .map(|idx| {
            let i = idx % na;
            let j = idx / na;
            p[i + j * nx]
        })
        .collect();
    let fp = matmul_nn(&fx, &pxx, na, na, na, 1.0);
    // transpose multiply: Pxx' = FP·Fx^T — implement directly
    let mut pxxn = vec![0.0; na * na];
    for i in 0..na {
        for j in 0..na {
            let mut s = 0.0;
            for l in 0..na {
                s += fp[i + l * na] * fx[j + l * na];
            }
            pxxn[i + j * na] = s;
        }
    }
    for i in 0..na {
        for j in 0..na {
            p[i + j * nx] = pxxn[i + j * na];
        }
    }
    // Pxi' = ki·Fx·Pxi
    let pxi: Vec<f64> = (0..na * ni)
        .map(|idx| {
            let i = idx % na;
            let j = idx / na;
            p[i + (na + j) * nx]
        })
        .collect();
    let pxin = matmul_nn(&fx, &pxi, na, ni, na, ki);
    for i in 0..na {
        for j in 0..ni {
            p[i + (na + j) * nx] = pxin[i + j * na];
            p[(na + j) + i * nx] = pxin[i + j * na];
        }
    }
    // Pxb' = Fx·Pxb
    let pxb: Vec<f64> = (0..na * nb)
        .map(|idx| {
            let i = idx % na;
            let j = idx / na;
            p[i + (na + ni + j) * nx]
        })
        .collect();
    let pxbn = matmul_nn(&fx, &pxb, na, nb, na, 1.0);
    for i in 0..na {
        for j in 0..nb {
            p[i + (na + ni + j) * nx] = pxbn[i + j * na];
            p[(na + ni + j) + i * nx] = pxbn[i + j * na];
        }
    }
    // iono block decay
    for i in 0..ni {
        for j in 0..ni {
            p[(na + i) + (na + j) * nx] *= ki * ki;
        }
    }
    for i in 0..ni {
        for j in 0..nb {
            p[(na + i) + (na + ni + j) * nx] *= ki;
        }
    }
    for i in 0..nb {
        for j in 0..ni {
            p[(na + ni + i) + (na + j) * nx] *= ki;
        }
    }
    false
}
