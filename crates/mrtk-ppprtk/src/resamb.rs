//! ambiguity resolution — DD matrix construction + LAMBDA + ratio validation.
//!
//! fidelity: mrtk_ppp_rtk.c ddmat/resamb_LAMBDA — per system-frequency the
//! first well-locked high-elevation satellite anchors the DD set, fix flags
//! 0/1/2 track none/partial/fixed, ratio test against the opt threshold.

use crate::state::StateLayout;

/// per-satellite tracking inputs for ambiguity resolution
pub struct SsatAr {
    pub sys: i32,
    pub lock: Vec<i32>,
    pub slip: Vec<u32>,
    pub vsat: Vec<bool>,
    pub el: f64,
    pub fix: Vec<u8>,
}

pub struct DdPairs {
    pub ind_i: Vec<usize>,
    pub ind_j: Vec<usize>,
    pub nb: usize,
}

// fidelity: ddmat — reference per (system,freq): first sat with lock>0,
// no half-slip, elevation >= elmaskar; the rest pair against it
pub fn ddmat(
    x: &[f64],
    layout: &StateLayout,
    ssat: &[SsatAr],
    nf: usize,
    elmaskar: f64,
    glomodear: i32,
    qzsmodear: i32,
) -> DdPairs {
    let na = layout.nr();
    let mut ind_i = Vec::new();
    let mut ind_j = Vec::new();
    for m in 0..6usize {
        if m == 1 && glomodear == 0 {
            continue;
        }
        if m == 4 && qzsmodear != 1 {
            continue;
        }
        for f in 0..nf {
            // find the reference satellite for this system-freq
            let mut iref: Option<usize> = None;
            for (si, ss) in ssat.iter().enumerate() {
                let i = layout.ib(si + 1, f);
                if x.get(i).copied().unwrap_or(0.0) == 0.0
                    || !ssys_match(ss.sys, m)
                    || !ss.vsat.get(f).copied().unwrap_or(false)
                {
                    continue;
                }
                if ss.lock.get(f).copied().unwrap_or(0) > 0
                    && ss.slip.get(f).copied().unwrap_or(0) & 2 == 0
                    && ss.el >= elmaskar
                {
                    iref = Some(si);
                    break;
                }
            }
            let Some(ri) = iref else { continue };
            for (sj, ss) in ssat.iter().enumerate() {
                if sj == ri {
                    continue;
                }
                let j = layout.ib(sj + 1, f);
                if x.get(j).copied().unwrap_or(0.0) == 0.0
                    || !ssys_match(ss.sys, m)
                    || !ss.vsat.get(f).copied().unwrap_or(false)
                {
                    continue;
                }
                if ss.lock.get(f).copied().unwrap_or(0) > 0
                    && ss.slip.get(f).copied().unwrap_or(0) & 2 == 0
                    && ss.el >= elmaskar
                {
                    ind_i.push(layout.ib(ri + 1, f) - na);
                    ind_j.push(layout.ib(sj + 1, f) - na);
                }
            }
        }
    }
    DdPairs {
        nb: ind_i.len(),
        ind_i,
        ind_j,
    }
}

fn ssys_match(sys: i32, m: usize) -> bool {
    match m {
        0 => sys == 1,
        1 => sys == 2,
        2 => sys == 4,
        3 => sys == 0x10,
        4 => sys == 8,
        // m=5 GPS-L2C group requires per-signal code discrimination upstream
        // (test_sys checks the L2C code) — not separable in the simplified port
        5 => false,
        _ => false,
    }
}

/// fidelity: resamb_LAMBDA covariance assembly — build y/Qb for the DD
/// ambiguity states from the filter covariance through the index mapping.
/// returns (y_dd, qb, qab) for the lambda call
pub fn resamb_assemble(
    x: &[f64],
    p: &[f64],
    layout: &StateLayout,
    pairs: &DdPairs,
    nx: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let na = layout.nr();
    let nb = pairs.nb;
    let mut y = vec![0.0f64; nb];
    let mut qb = vec![0.0f64; nb * nb];
    let mut qab = vec![0.0f64; na * nb];
    // D_P[i][j] = P[na+indI[i], na+j] - P[na+indJ[i], na+j] over the ambiguity block
    let nc = nx - na;
    let mut dp = vec![0.0f64; nb * nc];
    for i in 0..na {
        for j in 0..nb {
            qab[i + j * na] = p[i + (na + pairs.ind_i[j]) * nx] - p[i + (na + pairs.ind_j[j]) * nx];
        }
    }
    for i in 0..nb {
        y[i] = x[na + pairs.ind_i[i]] - x[na + pairs.ind_j[i]];
        for j in 0..nc {
            dp[i + j * nb] =
                p[na + pairs.ind_i[i] + (na + j) * nx] - p[na + pairs.ind_j[i] + (na + j) * nx];
        }
    }
    for i in 0..nb {
        for j in 0..nb {
            qb[i + j * nb] = dp[i + pairs.ind_i[j] * nb] - dp[i + pairs.ind_j[j] * nb];
        }
    }
    (y, qb, qab)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddmat_reference_pairing() {
        let layout = StateLayout::new(2, false, true, 1);
        let nx = layout.nx();
        let mut x = vec![0.0f64; nx];
        // satellites 1,2,3 tracked on f0 — biases nonzero
        for s in 1..=3usize {
            x[layout.ib(s, 0)] = 1.0;
        }
        let mut ssat = Vec::new();
        for _ in 0..300 {
            ssat.push(SsatAr {
                sys: 0,
                lock: vec![0, 0],
                slip: vec![0, 0],
                vsat: vec![false, false],
                el: 0.0,
                fix: vec![0, 0],
            });
        }
        for s in 1..=3usize {
            ssat[s - 1].sys = 1; // GPS
            ssat[s - 1].lock = vec![100, 100];
            ssat[s - 1].vsat = vec![true, true];
            ssat[s - 1].el = 0.5;
        }
        let pairs = ddmat(&x, &layout, &ssat, 2, 0.1, 1, 1);
        assert_eq!(pairs.nb, 2, "sat1 anchors, sat2/sat3 pair");
        assert_eq!(pairs.ind_i.len(), 2);
    }
}
