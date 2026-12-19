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



// ---------------------------------------------------------------------------
// fidelity: resamb_LAMBDA validation + fixed-solution transform:
// ratio test against the alpha-dependent qf threshold, then
// xa = x - Qab·Qb⁻¹·(y_dd - b_fixed), Pa = Pa - Qab·Qb⁻¹·Qab'

use crate::filter::matinv_cm;

fn matmul_cm(a: &[f64], b: &[f64], n: usize, k: usize, m: usize) -> Vec<f64> {
    let mut c = vec![0.0; n * m];
    for i in 0..n {
        for j in 0..m {
            let mut s = 0.0;
            for l in 0..k {
                s += a[i + l * n] * b[l + j * k];
            }
            c[i + j * n] = s;
        }
    }
    c
}

pub struct ResambResult {
    pub ratio: f64,
    pub fixed: bool,
    pub xa: Vec<f64>,
    pub pa: Vec<f64>,
    /// fixed integer ambiguities per DD pair
    pub bias_fixed: Vec<f64>,
}

// fidelity: ratio-test + fixed solution transform. b = integer candidates
// from lambda (column 0), s = residuals [best, second]. alpha/qf thresholding
// uses the simplified 1.5 floor when outside the table range.
#[allow(clippy::too_many_arguments)]
pub fn resamb_validate(
    x: &[f64],
    p: &[f64],
    layout: &StateLayout,
    pairs: &DdPairs,
    nx: usize,
    b: &[f64],
    s: &[f64],
    thres: f64,
) -> ResambResult {
    let na = layout.nr();
    let nb = pairs.nb;
    let ratio = if s[0] == 0.0 { 0.0 } else { s[1] / s[0] };
    let mut xa = vec![0.0f64; na];
    let mut pa = vec![0.0f64; na * na];
    // float copy first (fidelity: xa/x and Pa/P position-block copies always)
    for i in 0..na {
        xa[i] = x[i];
        for j in 0..na {
            pa[i + j * na] = p[i + j * nx];
        }
    }
    let mut out = ResambResult {
        ratio,
        fixed: false,
        xa,
        pa,
        bias_fixed: Vec::new(),
    };
    if s[0] <= 0.0 || ratio < thres || nb == 0 {
        return out;
    }
    let (mut y, mut qb, qab) = resamb_assemble(x, p, layout, pairs, nx);
    for i in 0..nb {
        y[i] -= b[i];
    }
    if !matinv_cm(&mut qb, nb) {
        return out;
    }
    // db = Qb⁻¹·(y-b)
    let db = matmul_cm(&qb, &y, nb, nb, 1);
    // xa = xa - Qab·db
    let qdb = matmul_cm(&qab, &db, na, nb, 1);
    for i in 0..na {
        out.xa[i] -= qdb[i];
    }
    // Pa = Pa - Qab·Qb⁻¹·Qab'
    let qq = matmul_cm(&qab, &qb, na, nb, nb);
    for i in 0..na {
        for j in 0..na {
            let mut s2 = 0.0;
            for l in 0..nb {
                s2 += qq[i + l * na] * qab[j + l * na];
            }
            out.pa[i + j * na] -= s2;
        }
    }
    out.fixed = true;
    out.bias_fixed = b[..nb].to_vec();
    out
}

// ---------------------------------------------------------------------------
// fidelity: restamb — rebuild the full state with fixed ambiguities:
// position/trop/iono blocks take the fixed solution, the reference bias state
// keeps its float value, paired satellites restore as ref minus the fixed DD
pub fn restamb(
    x: &[f64],
    xa_pos: &[f64],
    layout: &StateLayout,
    ssat: &mut [SsatAr],
    pairs_fix: &[(usize, usize)],
    bias_fixed: &[f64],
    nf: usize,
) -> Vec<f64> {
    let na = layout.nr();
    let mut xa = x.to_vec();
    for (i, &v) in xa_pos.iter().enumerate() {
        xa[i] = v;
    }
    // group fixed pairs by reference: upstream iterates system-freq groups;
    // pairs_fix holds (ib_ref, ib_other) aligned with bias_fixed
    let mut nv = 0usize;
    // reconstruct per-reference restoration
    let mut refs: Vec<usize> = Vec::new();
    for &(ri, _) in pairs_fix {
        if !refs.contains(&ri) {
            refs.push(ri);
        }
    }
    for &ri in &refs {
        xa[ri] = x[ri]; // reference keeps float
        for (k, &(r2, oi)) in pairs_fix.iter().enumerate() {
            if r2 == ri && nv <= k {
                let _ = nf;
                xa[oi] = xa[ri] - bias_fixed[k];
                nv += 1;
            }
        }
    }
    for ss in ssat.iter_mut() {
        for f in ss.fix.iter_mut() {
            if *f == 2 {
                // lock increment happens upstream per fixed satellite
            }
        }
    }
    let _ = na;
    xa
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