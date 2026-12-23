//! filter time-update chain.
//!
//! fidelity: mrtk_ppp_rtk.c udpos_ppp — position/velocity/acceleration random
//! propagation with ionosphere time-constant decay coupling the position,
//! ionosphere and bias covariance blocks. non-dynamics kinematic lane resets
//! position from the single-solution each epoch only at initialization.

use crate::state::{initx, StateLayout};

pub const VAR_POS: f64 = 30.0 * 30.0;
pub const VAR_VEL: f64 = 1.0;
pub const VAR_ACC: f64 = 1.0;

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
            initx(
                x,
                p,
                nx,
                rr,
                if std::env::var("SMALL_VAR").is_ok() {
                    1.0
                } else {
                    VAR_POS
                },
                i,
            );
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
    if dynamics && na >= 9 {
        for i in 0..6 {
            fx[i + (i + 3) * na] = tt;
        }
        for i in 0..3 {
            fx[i + (i + 6) * na] = tt * tt / 2.0;
        }
    } else if dynamics && na >= 6 {
        for i in 0..3 {
            fx[i + (i + 3) * na] = tt;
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
    // fidelity: upstream symmetrizes the cross-blocks before propagation —
    // Pxi = 0.5·(P[a,i] + P[i,a]) absorbing accumulated asymmetry
    let pxi: Vec<f64> = (0..na * ni)
        .map(|idx| {
            let i = idx % na;
            let j = idx / na;
            0.5 * (p[i + (na + j) * nx] + p[(na + j) + i * nx])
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
            0.5 * (p[i + (na + ni + j) * nx] + p[(na + ni + j) + i * nx])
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
    // fidelity: upstream udpos_ppp — acceleration process noise rotated from
    // the local ENU frame into ECEF and added to the acceleration block
    // (prn[3]=accel_h m/s², prn[4]=accel_v). without it the position covariance
    // collapses monotonically, the gain vanishes and the filter can never
    // correct its initial error — the convergence-stall mechanism
    if dynamics && na >= 9 && tt.abs() > 0.0 {
        // upstream conf values accel_h=0.2 accel_v=0.1
        let accel_h = 0.2;
        let accel_v = 0.1;
        // ENU diagonal covariance rotated to ECEF: Qv = E'·Q·E where E rows
        // are the east/north/up unit vectors at the receiver position
        let pos = mrtk_core::coord::ecef2pos(&[x[0], x[1], x[2]]);
        let (sp, cp) = pos[0].sin_cos();
        let (sl, cl) = pos[1].sin_cos();
        // rows: east, north, up (fidelity: upstream xyz2enu fill order)
        let e = [
            -sl,
            cl,
            0.0, // east
            -sp * cl,
            -sp * sl,
            cp, // north
            cp * cl,
            cp * sl,
            sp, // up
        ];
        let q = [
            accel_h * accel_h * tt.abs(),
            accel_h * accel_h * tt.abs(),
            accel_v * accel_v * tt.abs(),
        ];
        // Qv_ecef[i][j] = sum_k q_k * E[k][i] * E[k][j]
        for i in 0..3 {
            for j in 0..3 {
                let mut acc = 0.0;
                for k in 0..3 {
                    acc += q[k] * e[k * 3 + i] * e[k * 3 + j];
                }
                p[(i + 6) + (j + 6) * nx] += acc;
            }
        }
    } else if !dynamics && tt.abs() > 0.0 {
        // fidelity: upstream non-dynamics lane — process noise added to the
        // position block (stats_prnposith/v), ENU rotated to ECEF via covecef
        let prnpos_h = std::env::var("PRNPOS_H")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let prnpos_v = std::env::var("PRNPOS_V")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        if prnpos_h > 0.0 || prnpos_v > 0.0 {
            let pos = mrtk_core::coord::ecef2pos(&[x[0], x[1], x[2]]);
            let (sp, cp) = pos[0].sin_cos();
            let (sl, cl) = pos[1].sin_cos();
            let e = [-sl, cl, 0.0, -sp * cl, -sp * sl, cp, cp * cl, cp * sl, sp];
            let q = [
                prnpos_h * prnpos_h * tt.abs(),
                prnpos_h * prnpos_h * tt.abs(),
                prnpos_v * prnpos_v * tt.abs(),
            ];
            for i in 0..3 {
                for j in 0..3 {
                    let mut acc = 0.0;
                    for k in 0..3 {
                        acc += q[k] * e[k * 3 + i] * e[k * 3 + j];
                    }
                    p[i + j * nx] += acc;
                }
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// fidelity: udtrop — zwd init at INIT_ZWD with std[2]² variance, random-walk
// process noise; gradient states when tropopt>=ESTG
pub const INIT_ZWD: f64 = 0.001;
pub const VAR_GRA: f64 = 1e-6;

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
#[derive(Clone, Copy)]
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

// ---------------------------------------------------------------------------
// fidelity: udbias_ppp (ppp-rtk variant) — per-frequency carrier bias states.
// common-bias centering: new states initialize from the phase-minus-code
// difference minus the mean offset of already-tracking satellites, so the
// bias zero-mean datum is preserved across satellite additions.

#[derive(Clone, Copy)]
pub struct UdbiasParams {
    pub maxout: u32,
    pub minlock: i32,
    pub prn0: f64,
    pub std0: f64,
    pub modear_inst: bool,
    pub ionoopt_iflc: bool,
}

/// per-satellite tracking state needed by udbias
pub struct SsatBias {
    pub outc: Vec<u32>,
    pub lock: Vec<i32>,
    pub slip: Vec<u32>,
    pub pbreset: Vec<bool>,
}

#[allow(clippy::too_many_arguments)]
pub fn udbias(
    x: &mut [f64],
    p: &mut [f64],
    layout: &StateLayout,
    nx: usize,
    tt: f64,
    nf: usize,
    // (sat, cp_cycles, pr_m, lambda_m) per observation per freq slot — caller resolves
    obs: &[Vec<(i32, f64, f64, f64)>],
    ssat: &mut [SsatBias],
    params: &UdbiasParams,
) {
    // outage/reset pass over all satellites — fidelity: upstream increments
    // the outage counter unconditionally here. The counter means absence of a
    // correction-valid measurement, not absence of the raw carrier: ddres
    // clears it only after residual formation, while failed correction epochs
    // may restore it through the upstream gap bridge. In particular the raw
    // warmup before the first usable CLAS correction must overflow once and
    // reseed every phase-bias state at that first correction-valid epoch.
    for f in 0..nf {
        for (i, ss) in ssat.iter_mut().enumerate() {
            ss.outc[f] += 1;
            let reset = ss.outc[f] > params.maxout;
            let ib = layout.ib(i + 1, f);
            if ib < nx && x[ib] != 0.0 && (params.modear_inst || reset) {
                initx(x, p, nx, 0.0, 0.0, ib);
            }
            if !params.modear_inst && reset {
                ss.lock[f] = -params.minlock;
            }
        }
        // slip-driven reset for currently observed satellites. Upstream loops
        // the rover observations once per frequency; the per-frequency lanes
        // here all carry the same rover satellite list, so iterating every
        // lane would add the process noise NFREQ times per epoch.
        for &(sat, _, _, _) in obs[f.min(obs.len() - 1)].iter() {
            let j = layout.ib(sat as usize, f);
            if j >= nx {
                continue;
            }
            p[j + j * nx] += params.prn0 * params.prn0 * tt;
            let mut slip = ssat[(sat - 1) as usize].slip[f];
            if params.ionoopt_iflc && ssat[(sat - 1) as usize].slip.len() > 1 {
                slip |= ssat[(sat - 1) as usize].slip[1];
            }
            if params.modear_inst || slip & 1 == 0 {
                continue;
            }
            x[j] = 0.0;
            ssat[(sat - 1) as usize].lock[f] = -params.minlock;
        }
        // initialization pass — common-bias centering
        let obsf = &obs[f.min(obs.len() - 1)];
        let mut bias = vec![0.0f64; obsf.len()];
        let mut offset = 0.0;
        let mut cnt = 0usize;
        for (k, &(sat, cp, pr, lami)) in obsf.iter().enumerate() {
            if cp == 0.0 || pr == 0.0 || lami == 0.0 {
                continue;
            }
            bias[k] = cp * lami - pr;
            let ib = layout.ib(sat as usize, f);
            if ib < nx && x[ib] != 0.0 {
                offset += bias[k] - x[ib] * lami;
                cnt += 1;
            }
        }
        if std::env::var("UBDBG").is_ok() {
            let sats: Vec<String> = obsf
                .iter()
                .map(|e| format!("{}({:.0},{:.0})", e.0, e.1, e.2))
                .collect();
            eprintln!(
                "ub f{} obslen={} cnt={} sats={}",
                f,
                obsf.len(),
                cnt,
                sats.join(",")
            );
        }
        let com_bias = if cnt > 0 { offset / cnt as f64 } else { 0.0 };
        for (k, &(sat, _, _, lami)) in obsf.iter().enumerate() {
            if bias[k] == 0.0 {
                continue;
            }
            let ib = layout.ib(sat as usize, f);
            if ib >= nx || x[ib] != 0.0 || lami == 0.0 {
                continue;
            }
            initx(
                x,
                p,
                nx,
                (bias[k] - com_bias) / lami,
                params.std0 * params.std0,
                ib,
            );
            ssat[(sat - 1) as usize].lock[f] = -params.minlock;
            ssat[(sat - 1) as usize].pbreset[f] = true;
        }
    }
}

// ---------------------------------------------------------------------------
// fidelity: prectrop2 — wet mapping times ztd state, with optional horizontal
// gradient states; dtdx = partials wrt the trop states [ztd, gn, ge]
pub fn prectrop2(
    m_w_base: f64,
    azel: &[f64; 2],
    trop_estg: bool,
    x_it: f64,
    x_it1: f64,
    x_it2: f64,
) -> (f64, [f64; 3]) {
    let mut m_w = m_w_base;
    let mut dtdx = [0.0f64; 3];
    if trop_estg && azel[1] > 0.0 {
        let cotz = 1.0 / azel[1].tan();
        let grad_n = m_w * cotz * azel[0].cos();
        let grad_e = m_w * cotz * azel[0].sin();
        m_w += grad_n * x_it1 + grad_e * x_it2;
        dtdx[1] = grad_n * x_it;
        dtdx[2] = grad_e * x_it;
    }
    dtdx[0] = m_w;
    (m_w * x_it, dtdx)
}

// ---------------------------------------------------------------------------
// fidelity: set_init_pb — single-satellite phase-bias re-initialization with
// the same common-bias centering as udbias, used on channel switches and
// reference-satellite changes mid-epoch
#[allow(clippy::too_many_arguments)]
pub fn set_init_pb(
    x: &mut [f64],
    p: &mut [f64],
    layout: &StateLayout,
    nx: usize,
    // (sat, cp, pr, lam) per observation at this frequency
    obsf: &[(i32, f64, f64, f64)],
    target_sat: i32,
    f: usize,
    std0: f64,
    minlock: i32,
    ssat_lock: &mut [i32],
    ssat_pbreset: &mut [bool],
) {
    let mut offset = 0.0;
    let mut cnt = 0usize;
    let mut bias = vec![0.0f64; obsf.len()];
    for (k, &(sat, cp, pr, lami)) in obsf.iter().enumerate() {
        if cp == 0.0 || pr == 0.0 || lami == 0.0 {
            continue;
        }
        bias[k] = cp * lami - pr;
        let ib = layout.ib(sat as usize, f);
        if ib < nx && x[ib] != 0.0 {
            offset += bias[k] - x[ib] * lami;
            cnt += 1;
        }
    }
    let com_bias = if cnt > 0 { offset / cnt as f64 } else { 0.0 };
    for (k, &(sat, _, _, lami)) in obsf.iter().enumerate() {
        if sat != target_sat || bias[k] == 0.0 || lami == 0.0 {
            continue;
        }
        let ib = layout.ib(sat as usize, f);
        if ib >= nx {
            continue;
        }
        if std::env::var("BIASRESET_DEBUG").is_ok() {
            eprintln!(
                "biasreset sat{} f{} val={:.2}",
                sat,
                f,
                (bias[k] - com_bias) / lami
            );
        }
        initx(x, p, nx, (bias[k] - com_bias) / lami, std0 * std0, ib);
        let si = (sat - 1) as usize;
        if si < ssat_lock.len() {
            ssat_lock[si] = -minlock;
            ssat_pbreset[si] = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn udbias_outage_counts_raw_observation_warmup_as_outage() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        let mut p = vec![0.0; nx * nx];
        let params = UdbiasParams {
            maxout: 1,
            minlock: 5,
            prn0: 0.001,
            std0: 100.0,
            modear_inst: false,
            ionoopt_iflc: false,
        };
        let obs = vec![vec![(1, 1000.0, 150.0, 0.19)]];
        let mut ssat = vec![SsatBias {
            outc: vec![0],
            lock: vec![0],
            slip: vec![0],
            pbreset: vec![false],
        }];
        udbias(
            &mut x, &mut p, &layout, nx, 1.0, 1, &obs, &mut ssat, &params,
        );
        assert!(x[layout.ib(1, 0)] != 0.0);
        ssat[0].lock[0] = 3;
        udbias(
            &mut x, &mut p, &layout, nx, 1.0, 1, &obs, &mut ssat, &params,
        );
        assert_eq!(ssat[0].outc[0], 2);
        assert_eq!(ssat[0].lock[0], -5);
    }
}
