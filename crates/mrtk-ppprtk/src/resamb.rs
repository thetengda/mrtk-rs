//! ambiguity resolution — DD matrix construction + LAMBDA + ratio validation.
//!
//! fidelity: mrtk_ppp_rtk.c ddmat/resamb_LAMBDA — per system-frequency the
//! first well-locked high-elevation satellite anchors the DD set, fix flags
//! 0/1/2 track none/partial/fixed, ratio test against the opt threshold.

use crate::state::StateLayout;

/// per-satellite tracking inputs for ambiguity resolution
#[derive(Clone)]
pub struct SsatAr {
    /// upstream ssat.vs — the satellite was accepted by the SPP seed or by a
    /// formed PPP-RTK phase DD row this epoch. Detailed status output keys on it.
    pub vs: bool,
    /// upstream ssat.azel[0] in radians; elevation remains the existing el field
    pub az: f64,
    pub outc: Vec<u32>,
    pub sys: i32,
    pub lock: Vec<i32>,
    pub slip: Vec<u32>,
    pub pbreset: Vec<bool>,
    pub vsat: Vec<bool>,
    pub el: f64,
    pub fix: Vec<u8>,
    /// upstream ssat.resp/resc — pseudorange/carrier DD residuals written by
    /// the latest ddres pass and cleared at the start of every such pass
    pub resp: Vec<f64>,
    pub resc: Vec<f64>,
    /// upstream ssat.snr in SNR_UNIT=0.001 dB-Hz units
    pub snr: Vec<u16>,
    /// upstream ssat.slipc — set when the epoch slip bit1 is present
    pub slipc: Vec<u8>,
    /// upstream ssat.rejc — dispersive/non-dispersive validation rejection count
    pub rejc: Vec<u32>,
    /// upstream ssat.code — OBSCODES index of the raw receiver signal used
    /// in each frequency slot, recorded by zdres measurement assembly
    pub code: Vec<u8>,
}

// fidelity: mrtk_ppp_rtk.c qf[6][60] — F-distribution ratio-test thresholds by significance level (rows: 0.1%/0.5%/1%/5%/10%/20% — upstream alpha index 0..5) and dof nb-1
pub const QF: [[f64; 60]; 6] = [
    [
        405284.07, 999.00, 141.11, 53.44, 29.75, 20.03, 15.02, 12.05, 10.11, 8.75, 7.76, 7.00,
        6.41, 5.93, 5.54, 5.20, 4.92, 4.68, 4.47, 4.29, 4.13, 3.98, 3.85, 3.74, 3.63, 3.53, 3.44,
        3.36, 3.29, 3.22, 3.15, 3.09, 3.04, 2.98, 2.93, 2.89, 2.84, 2.80, 2.76, 2.73, 2.69, 2.66,
        2.63, 2.60, 2.57, 2.54, 2.51, 2.49, 2.46, 2.44, 2.42, 2.40, 2.38, 2.36, 2.34, 2.32, 2.30,
        2.28, 2.27, 2.25,
    ],
    [
        16210.72, 199.00, 47.47, 23.15, 14.94, 11.07, 8.89, 7.50, 6.54, 5.85, 5.32, 4.91, 4.57,
        4.30, 4.07, 3.87, 3.71, 3.56, 3.43, 3.32, 3.22, 3.12, 3.04, 2.97, 2.90, 2.84, 2.78, 2.72,
        2.67, 2.63, 2.58, 2.54, 2.51, 2.47, 2.44, 2.41, 2.38, 2.35, 2.32, 2.30, 2.27, 2.25, 2.23,
        2.21, 2.19, 2.17, 2.15, 2.13, 2.11, 2.10, 2.08, 2.07, 2.05, 2.04, 2.02, 2.01, 2.00, 1.99,
        1.97, 1.96,
    ],
    [
        4052.18, 99.00, 29.46, 15.98, 10.97, 8.47, 6.99, 6.03, 5.35, 4.85, 4.46, 4.16, 3.91, 3.70,
        3.52, 3.37, 3.24, 3.13, 3.03, 2.94, 2.86, 2.78, 2.72, 2.66, 2.60, 2.55, 2.51, 2.46, 2.42,
        2.39, 2.35, 2.32, 2.29, 2.26, 2.23, 2.21, 2.18, 2.16, 2.14, 2.11, 2.09, 2.08, 2.06, 2.04,
        2.02, 2.01, 1.99, 1.98, 1.96, 1.95, 1.94, 1.92, 1.91, 1.90, 1.89, 1.88, 1.87, 1.86, 1.85,
        1.84,
    ],
    [
        161.45, 19.00, 9.28, 6.39, 5.05, 4.28, 3.79, 3.44, 3.18, 2.98, 2.82, 2.69, 2.58, 2.48,
        2.40, 2.33, 2.27, 2.22, 2.17, 2.12, 2.08, 2.05, 2.01, 1.98, 1.96, 1.93, 1.90, 1.88, 1.86,
        1.84, 1.82, 1.80, 1.79, 1.77, 1.76, 1.74, 1.73, 1.72, 1.70, 1.69, 1.68, 1.67, 1.66, 1.65,
        1.64, 1.63, 1.62, 1.62, 1.61, 1.60, 1.59, 1.58, 1.58, 1.57, 1.56, 1.56, 1.55, 1.55, 1.54,
        1.53,
    ],
    [
        39.86, 9.00, 5.39, 4.11, 3.45, 3.05, 2.78, 2.59, 2.44, 2.32, 2.23, 2.15, 2.08, 2.02, 1.97,
        1.93, 1.89, 1.85, 1.82, 1.79, 1.77, 1.74, 1.72, 1.70, 1.68, 1.67, 1.65, 1.63, 1.62, 1.61,
        1.59, 1.58, 1.57, 1.56, 1.55, 1.54, 1.53, 1.52, 1.51, 1.51, 1.50, 1.49, 1.48, 1.48, 1.47,
        1.46, 1.46, 1.45, 1.45, 1.44, 1.44, 1.43, 1.43, 1.42, 1.42, 1.41, 1.41, 1.40, 1.40, 1.40,
    ],
    [
        9.47, 4.00, 2.94, 2.48, 2.23, 2.06, 1.94, 1.86, 1.79, 1.73, 1.69, 1.65, 1.61, 1.58, 1.56,
        1.54, 1.52, 1.50, 1.48, 1.47, 1.45, 1.44, 1.43, 1.42, 1.41, 1.40, 1.39, 1.38, 1.37, 1.36,
        1.36, 1.35, 1.34, 1.34, 1.33, 1.33, 1.32, 1.32, 1.31, 1.31, 1.30, 1.30, 1.30, 1.29, 1.29,
        1.28, 1.28, 1.28, 1.27, 1.27, 1.27, 1.26, 1.26, 1.26, 1.26, 1.25, 1.25, 1.25, 1.25, 1.24,
    ],
];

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
    ssat: &mut [SsatAr],
    nf: usize,
    elmaskar: f64,
    glomodear: i32,
    qzsmodear: i32,
) -> DdPairs {
    let na = layout.nr();
    let mut ind_i = Vec::new();
    let mut ind_j = Vec::new();
    // fidelity: ddmat rewrites the fix flags on every AR attempt. Failed
    // candidates are 1, reference/pair members 2; stale flags from a prior
    // epoch or prior partial-AR trial must not leak into restamb/holdamb.
    for ss in ssat.iter_mut() {
        ss.fix.fill(0);
    }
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
            for (si, ss) in ssat.iter_mut().enumerate() {
                let i = layout.ib(si + 1, f);
                if x.get(i).copied().unwrap_or(0.0) == 0.0
                    || !test_sys(ss.sys, m, qzsmodear, ssat_code(ss, f))
                    || !ss.vsat.get(f).copied().unwrap_or(false)
                {
                    continue;
                }
                if ss.lock.get(f).copied().unwrap_or(0) > 0
                    && ss.slip.get(f).copied().unwrap_or(0) & 2 == 0
                    && ss.el >= elmaskar
                {
                    ss.fix[f] = 2;
                    iref = Some(si);
                    break;
                }
                ss.fix[f] = 1;
            }
            let Some(ri) = iref else { continue };
            for (sj, ss) in ssat.iter_mut().enumerate() {
                if sj == ri {
                    continue;
                }
                let j = layout.ib(sj + 1, f);
                if x.get(j).copied().unwrap_or(0.0) == 0.0
                    || !test_sys(ss.sys, m, qzsmodear, ssat_code(ss, f))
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
                    ss.fix[f] = 2;
                    if std::env::var("PAIRDBG").is_ok() {
                        eprintln!("pair m={} f={} ref={} mem={}", m, f, ri + 1, sj + 1);
                    }
                } else {
                    ss.fix[f] = 1;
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

fn test_sys(sys: i32, m: usize, qzsmodear: i32, code: i32) -> bool {
    // fidelity: upstream mrtk_ppp_rtk.c test_sys. sys uses the same bitmask
    // encoding as navsys_code; code is the zdres-recorded OBSCODES index.
    const CODE_L2X: i32 = 18;
    match sys {
        0x01 => m == if code == CODE_L2X { 5 } else { 0 },
        0x10 => m == if qzsmodear == 2 { 0 } else { 4 },
        0x40 => m == 0,
        0x04 => m == 1,
        0x08 => m == 2,
        0x20 => m == 3,
        _ => false,
    }
}

fn ssat_code(ss: &SsatAr, f: usize) -> i32 {
    ss.code.get(f).copied().unwrap_or(0) as i32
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

#[cfg(not(feature = "lapack-ffi"))]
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
    /// (sat-1, freq) members of the dd pairs — the fix/hold marking set
    pub pairs_used: Vec<(usize, usize)>,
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
    let mut pairs_used: Vec<(usize, usize)> = Vec::new();
    for k in 0..nb {
        for idx in [pairs.ind_i[k], pairs.ind_j[k]] {
            let sat0 = idx % 300;
            let fr = idx / 300;
            pairs_used.push((sat0, fr));
        }
    }
    pairs_used.sort_unstable();
    pairs_used.dedup();
    let mut out = ResambResult {
        ratio,
        fixed: false,
        xa,
        pa,
        bias_fixed: Vec::new(),
        pairs_used,
    };
    // fidelity: upstream F-test — thres=qf[alpha][nb-1] with alpha=5 (10% per
    // conf ambiguity_resolution.thresholds alpha="10%"); the fixed-3.0 gate had
    // rejected upstream-passing ratios 2.0-2.6, blocking early fixes (12-23)
    // fidelity: upstream effective thresholds are the qf row-4 values —
    // trace evidence: nb=8 thres=2.59, nb=6 thres=3.05 match qf[4][dof]
    // exactly (12-24 terminal audit). the row-5 recompute made validation
    // ~25% more lenient than upstream: wrong-lane fixes passed at ratios
    // 1.7-2.1 that upstream rejects (ratio 1.70 @nb12 passed vs upstream
    // gate 2.15). use the caller-passed row-4 threshold.
    let thres_eff = if nb >= 2 && thres > 0.0 {
        thres
    } else if nb >= 2 && nb - 1 < 60 {
        QF[4][nb - 1]
    } else {
        1.5
    };
    if s[0] <= 0.0 || ratio < thres_eff || nb == 0 {
        return out;
    }
    let (mut y, mut qb, qab) = resamb_assemble(x, p, layout, pairs, nx);
    if std::env::var("QB_DEBUG").is_ok() {
        // qbprobe counterpart — DD ambiguity covariance diagonal before inversion;
        // upstream reference values at first fix ~0.23-1.52 cycles^2
        let d: Vec<String> = (0..qb.len().min(nb * nb))
            .step_by(nb.max(1) + 1)
            .map(|i| format!("{:.4}", qb[i]))
            .collect();
        eprintln!("qbdiag n{} {}", nb, d.join(" "));
    }
    for i in 0..nb {
        y[i] -= b[i];
    }
    if !matinv_cm(&mut qb, nb) {
        return out;
    }
    // db = Qb⁻¹·(y-b); xa/Pa transforms use BLAS in the same operation
    // order as upstream because this stiff covariance recursion is part of
    // the numerical baseline.
    #[cfg(feature = "lapack-ffi")]
    {
        let mut db = vec![0.0f64; nb];
        unsafe {
            crate::filter::lapack::gemm(
                b'N', b'N', nb as i32, 1, nb as i32, 1.0, &qb, &y, 0.0, &mut db,
            );
            crate::filter::lapack::gemm(
                b'N',
                b'N',
                na as i32,
                1,
                nb as i32,
                -1.0,
                &qab,
                &db,
                1.0,
                &mut out.xa,
            );
        }
        let mut qq = vec![0.0f64; na * nb];
        unsafe {
            crate::filter::lapack::gemm(
                b'N', b'N', na as i32, nb as i32, nb as i32, 1.0, &qab, &qb, 0.0, &mut qq,
            );
            crate::filter::lapack::gemm(
                b'N',
                b'T',
                na as i32,
                na as i32,
                nb as i32,
                -1.0,
                &qq,
                &qab,
                1.0,
                &mut out.pa,
            );
        }
    }
    #[cfg(not(feature = "lapack-ffi"))]
    {
        let db = matmul_cm(&qb, &y, nb, nb, 1);
        let qdb = matmul_cm(&qab, &db, na, nb, 1);
        for i in 0..na {
            out.xa[i] -= qdb[i];
        }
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
    }
    // fidelity-fix: xa must span the FULL state vector — the reduced adjustment
    // covers only nr states; downstream validation iterates nx and previously
    // read 0.0 for every bias state, subtracting the entire float ambiguity
    // from each phase row (postfix chi garbage, holdamb never gated correctly).
    // extend with the float copy and reconstruct fixed DD biases member=ref-b
    // (upstream restamb semantics)
    let nx_full = x.len();
    let mut xa_full = x.to_vec();
    let ncopy = na.min(nx_full);
    xa_full[..ncopy].copy_from_slice(&out.xa[..ncopy]);
    for k in 0..nb {
        let ri = pairs.ind_i[k] + na;
        let oi = pairs.ind_j[k] + na;
        if ri < nx_full && oi < nx_full {
            xa_full[oi] = xa_full[ri] - b[k];
        }
    }
    out.xa = xa_full;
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
#[allow(clippy::items_after_test_module)]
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
                vs: false,
                az: 0.0,
                sys: 0,
                lock: vec![0, 0, 0],
                slip: vec![0, 0],
                pbreset: vec![false, false],
                vsat: vec![false, false],
                el: 0.0,
                fix: vec![0, 0],
                resp: vec![0.0, 0.0],
                resc: vec![0.0, 0.0],
                snr: vec![0, 0],
                slipc: vec![0, 0],
                rejc: vec![0, 0],
                code: vec![0, 0],
                outc: vec![0, 0, 0],
            });
        }
        for s in 1..=3usize {
            ssat[s - 1].sys = 1; // GPS
            ssat[s - 1].lock = vec![100, 100];
            ssat[s - 1].vsat = vec![true, true];
            ssat[s - 1].el = 0.5;
        }
        ssat[2].fix[0] = 3;
        ssat[3].fix[0] = 3;
        let pairs = ddmat(&x, &layout, &mut ssat, 2, 0.1, 1, 1);
        assert_eq!(pairs.nb, 2, "sat1 anchors, sat2/sat3 pair");
        assert_eq!(pairs.ind_i.len(), 2);
        assert_eq!(ssat[0].fix[0], 2, "reference is a fix candidate");
        assert_eq!(ssat[1].fix[0], 2, "pair member is a fix candidate");
        assert_eq!(ssat[2].fix[0], 2, "stale hold flag is rewritten");
        assert_eq!(ssat[3].fix[0], 0, "non-candidate stale flag is cleared");
    }

    #[test]
    fn ddmat_separates_gps_l2x_group_like_upstream() {
        let layout = StateLayout::new(2, false, true, 1);
        let nx = layout.nx();
        let mut x = vec![0.0f64; nx];
        for s in 1..=3usize {
            x[layout.ib(s, 0)] = 1.0;
        }
        let mut ssat = Vec::new();
        for _ in 0..300 {
            ssat.push(SsatAr {
                vs: false,
                az: 0.0,
                sys: 1,
                lock: vec![100, 100],
                slip: vec![0, 0],
                pbreset: vec![false, false],
                vsat: vec![true, true],
                el: 0.5,
                fix: vec![0, 0],
                resp: vec![0.0, 0.0],
                resc: vec![0.0, 0.0],
                snr: vec![0, 0],
                slipc: vec![0, 0],
                rejc: vec![0, 0],
                code: vec![0, 0],
                outc: vec![0, 0, 0],
            });
        }
        ssat[0].code[0] = 20; // L2W: group 0, no same-group member here
        ssat[1].code[0] = 18; // L2X: group 5 reference
        ssat[2].code[0] = 18; // L2X: group 5 member
        let pairs = ddmat(&x, &layout, &mut ssat, 1, 0.1, 1, 1);
        assert_eq!(pairs.nb, 1, "only the two L2X satellites pair");
        assert_eq!(
            ssat[0].fix[0], 2,
            "upstream marks even a memberless reference as fix candidate"
        );
        assert_eq!(ssat[1].fix[0], 2);
        assert_eq!(ssat[2].fix[0], 2);
    }
}

// ---------------------------------------------------------------------------
// fidelity: holdamb — after a validated fix (chi-square < hold threshold),
// the fixed integer double-differences are pinned as pseudo-measurements with
// variance varholdamb, pulling the float biases onto the integers every epoch.
// satellites at fix[f]==2 enter the hold set and become fix[f]==3

#[allow(clippy::too_many_arguments)]
pub fn holdamb(
    x: &mut [f64],
    p: &mut [f64],
    xa: &[f64],
    ssat: &mut [SsatAr],
    layout: &StateLayout,
    nf: usize,
    elmaskhold: f64,
    varholdamb: f64,
    glomodear: i32,
    qzsmodear: i32,
) -> usize {
    let nx = x.len();
    let _na = layout.nr();
    let maxsat = ssat.len();
    let mut index: Vec<usize> = Vec::new();
    let mut v: Vec<f64> = Vec::new();
    let mut h = vec![0.0f64; 0];
    // collect held candidates per frequency — upstream iterates system groups;
    // the per-group reference collapse is equivalent for single-epoch pinning
    let mut rows: Vec<Vec<usize>> = Vec::new();
    // fidelity: upstream test_sys grouping — DD constraints form within each
    // system group separately (mrtk_ppp_rtk.c holdamb m-loop); cross-system
    // pairs are not jointly integer through the inter-system bias and inject
    // drift when pinned. canonical sat bands: GPS 1-32/SBS 183+/GLO 33-59/
    // GAL 60-95/QZS 96-105/CMP 106-168 (QZS shares the GPS group when
    // qzsmodear=2 — not the claslib lane)
    // fidelity: upstream loops system outer, frequency inner. Constraint row
    // order is part of the numerical baseline of the stiff hold update.
    for m in 0..6usize {
        if m == 1 && glomodear == 0 {
            continue;
        }
        if m == 4 && qzsmodear != 1 {
            continue;
        }
        for f in 0..nf {
            let mut group: Vec<(usize, usize)> = Vec::new();
            for (i, s) in ssat.iter().enumerate().take(maxsat) {
                if test_sys(s.sys, m, qzsmodear, ssat_code(s, f))
                    && s.fix[f] == 2
                    && s.vsat[f]
                    && s.el >= elmaskhold
                {
                    group.push((i, layout.ib(i + 1, f)));
                }
            }
            if group.is_empty() {
                continue;
            }
            rows.push(Vec::new());
            let ridx = rows.len() - 1;
            let ref_ib = group[0].1;
            for &(si, ib) in group.iter() {
                ssat[si].fix[f] = 3;
                index.push(ib);
            }
            for (k, &(_si, ib)) in group.iter().enumerate().skip(1) {
                let vv = (xa[ref_ib] - xa[ib]) - (x[ref_ib] - x[ib]);
                v.push(vv);
                rows[ridx].push(k); // marker
                let mut row = vec![0.0f64; nx];
                row[ref_ib] = 1.0;
                row[ib] = -1.0;
                h.extend_from_slice(&row);
            }
        }
    }
    let nv = v.len();
    if nv == 0 {
        return 0;
    }
    // h currently row-major nv×nx — filter needs column-major nx×nv: transpose
    let mut hcm = vec![0.0f64; nx * nv];
    for r in 0..nv {
        for c in 0..nx {
            hcm[c + r * nx] = h[r * nx + c];
        }
    }
    let mut r = vec![0.0f64; nv * nv];
    for i in 0..nv {
        r[i + i * nv] = varholdamb;
    }
    if let Some(out) = crate::filter::filter2_update(x, p, &hcm, &v, &r, nx, nv) {
        x.copy_from_slice(&out.xp);
        p.copy_from_slice(&out.pp);
    }
    nv
}
