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

// ---------------------------------------------------------------------------
// fidelity: udtrop — zwd init at INIT_ZWD with std[2]² variance, random-walk
// process noise; gradient states when tropopt>=ESTG
pub const INIT_ZWD: f64 = 0.15;
pub const VAR_GRA: f64 = 0.01 * 0.01;

#[allow(clippy::too_many_arguments)]
pub fn udtrop(
    x: &mut [f64],
    p: &mut [f64],
    layout: &StateLayout,
    nx: usize,
    tt: f64,
    std2: f64,
    prn2: f64,
    trop_estg: bool,
) {
    let j = layout.it();
    if x[j] == 0.0 {
        initx(x, p, nx, INIT_ZWD, std2 * std2, j);
        if trop_estg {
            for k in 0..2 {
                initx(x, p, nx, 1e-6, VAR_GRA, j + 1 + k);
            }
        }
    } else {
        p[j + j * nx] += prn2 * prn2 * tt;
        if trop_estg {
            for k in 0..2 {
                let jj = j + 1 + k;
                p[jj + jj * nx] += (prn2 * 0.3) * (prn2 * 0.3) * tt.abs();
            }
        }
    }
}

// fidelity: udion — per-satellite slant iono states: init 1e-6/std[1]² on first
// sight, outc overflow resets the state, elevation-scaled process noise with
// optional adaptive clamping (IONOOPT_EST_ADPT keeps q inside [prn1², prnionomax²])
pub struct UdionParams {
    pub std1: f64,
    pub prn1: f64,
    pub prnionomax: f64,
    pub adaptive: bool,
    pub maxout: u32,
}

#[allow(clippy::too_many_arguments)]
pub fn udion(
    x: &mut [f64],
    p: &mut [f64],
    q: &mut [f64],
    layout: &StateLayout,
    nx: usize,
    tt: f64,
    obs_sats: &[i32],
    ssat_el: &[f64],
    ssat_outc_max: &[u32],
    params: &UdionParams,
) {
    // reset pass — satellites tracked but over the outage count lose the state
    for &sat in obs_sats {
        let j = layout.ii(sat as usize);
        if j >= nx || x[j] == 0.0 {
            continue;
        }
        let si = (sat - 1) as usize;
        if ssat_outc_max.get(si).copied().unwrap_or(0) > params.maxout {
            x[j] = 0.0;
        }
    }
    // init/process-noise pass
    for &sat in obs_sats {
        let j = layout.ii(sat as usize);
        if j >= nx {
            continue;
        }
        if x[j] == 0.0 {
            initx(x, p, nx, 1e-6, params.std1 * params.std1, j);
            q[j + j * nx] = 0.0;
        } else {
            let el = ssat_el.get((sat - 1) as usize).copied().unwrap_or(0.0);
            let fact = el.cos();
            let qi = if params.adaptive {
                if q[j + j * nx] == 0.0 {
                    q[j + j * nx] = (params.prn1 * fact) * (params.prn1 * fact);
                } else if q[j + j * nx] > params.prnionomax * params.prnionomax {
                    q[j + j * nx] = params.prnionomax * params.prnionomax;
                } else if q[j + j * nx] < params.prn1 * params.prn1 {
                    q[j + j * nx] = params.prn1 * params.prn1;
                }
                q[j + j * nx]
            } else {
                let v = (params.prn1 * fact) * (params.prn1 * fact);
                q[j + j * nx] = v;
                v
            };
            p[j + j * nx] += qi * tt;
        }
    }
}
