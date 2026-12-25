//! measurement update — Joseph-form covariance with measurement rejection.
//!
//! fidelity: mrtk_ppp_rtk.c filter2_ — F=P·H, Q=H'·P·H+R, accept/reject rows
//! by the residual test, K=F·Q^-1, xp=x+K·v, Joseph covariance (I-KH')P(I-KH')'
//! plus the K·R·K' measurement-noise restoration term.

// LAPACK FFI — the upstream reference binary is compiled with LAPACK/BLAS.
// Matrix factorization and multiplication ordering is part of the numerical
// baseline for the stiff fix-and-hold covariance recursion.
#[cfg(feature = "lapack-ffi")]
pub(crate) mod lapack {
    pub type DenseFilterResult = Option<(Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>)>;

    extern "C" {
        fn dgemm_(
            transa: *const u8,
            transb: *const u8,
            m: *const i32,
            n: *const i32,
            k: *const i32,
            alpha: *const f64,
            a: *const f64,
            lda: *const i32,
            b: *const f64,
            ldb: *const i32,
            beta: *const f64,
            c: *mut f64,
            ldc: *const i32,
        );
        fn dgetrf_(
            m: *const i32,
            n: *const i32,
            a: *mut f64,
            lda: *const i32,
            ipiv: *mut i32,
            info: *mut i32,
        );
        fn dgetri_(
            n: *const i32,
            a: *mut f64,
            lda: *const i32,
            ipiv: *const i32,
            work: *mut f64,
            lwork: *const i32,
            info: *mut i32,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub unsafe fn gemm(
        ta: u8,
        tb: u8,
        m: i32,
        n: i32,
        k: i32,
        alpha: f64,
        a: &[f64],
        b: &[f64],
        beta: f64,
        c: &mut [f64],
    ) {
        let (lda, ldb, ldc) = (
            if ta == b'N' { m.max(1) } else { k.max(1) },
            if tb == b'N' { k.max(1) } else { n.max(1) },
            m.max(1),
        );
        dgemm_(
            &ta,
            &tb,
            &m,
            &n,
            &k,
            &alpha,
            a.as_ptr(),
            &lda,
            b.as_ptr(),
            &ldb,
            &beta,
            c.as_mut_ptr(),
            &ldc,
        );
    }

    pub fn matinv(a: &mut [f64], n: usize) -> bool {
        unsafe {
            let ni = n as i32;
            let mut ipiv = vec![0i32; n];
            let mut info = 0i32;
            dgetrf_(&ni, &ni, a.as_mut_ptr(), &ni, ipiv.as_mut_ptr(), &mut info);
            if info != 0 {
                return false;
            }
            let lwork = n * 16;
            let mut work = vec![0.0; lwork];
            dgetri_(
                &ni,
                a.as_mut_ptr(),
                &ni,
                ipiv.as_ptr(),
                work.as_mut_ptr(),
                &(lwork as i32),
                &mut info,
            );
            info == 0
        }
    }

    /// exact replica of upstream filter_ (mrtk_mat.c), without compaction.
    pub fn filter_dense(
        x: &[f64],
        p: &[f64],
        h: &[f64],
        v: &[f64],
        r: &[f64],
        n: usize,
        m: usize,
    ) -> DenseFilterResult {
        unsafe {
            let (ni, mi) = (n as i32, m as i32);
            let mut f = vec![0.0; n * m];
            let mut q = r.to_vec();
            let mut k_gain = vec![0.0; n * m];
            let mut a_eye = vec![0.0; n * n];
            for i in 0..n {
                a_eye[i + i * n] = 1.0;
            }
            let mut ap = vec![0.0; n * n];
            gemm(b'N', b'N', ni, mi, ni, 1.0, p, h, 0.0, &mut f);
            gemm(b'T', b'N', mi, mi, ni, 1.0, h, &f, 1.0, &mut q);
            if !matinv(&mut q, m) {
                return None;
            }
            gemm(b'N', b'N', ni, mi, mi, 1.0, &f, &q, 0.0, &mut k_gain);
            let mut xp = x.to_vec();
            gemm(b'N', b'N', ni, 1, mi, 1.0, &k_gain, v, 1.0, &mut xp);
            gemm(b'N', b'T', ni, ni, mi, -1.0, &k_gain, h, 1.0, &mut a_eye);
            gemm(b'N', b'N', ni, ni, ni, 1.0, &a_eye, p, 0.0, &mut ap);
            let mut pp = vec![0.0; n * n];
            gemm(b'N', b'T', ni, ni, ni, 1.0, &ap, &a_eye, 0.0, &mut pp);
            gemm(b'N', b'N', ni, mi, mi, 1.0, &k_gain, r, 0.0, &mut f);
            gemm(b'N', b'T', ni, ni, mi, 1.0, &f, &k_gain, 1.0, &mut pp);
            Some((xp, pp, q, k_gain))
        }
    }
}

/// column-major matrix multiply c = a·b, a:(n,k) b:(k,m) → c:(n,m)
/// cache-friendly ordering: inner loop over i (contiguous in column-major)
#[cfg(not(feature = "lapack-ffi"))]
fn matmul(a: &[f64], b: &[f64], n: usize, k: usize, m: usize) -> Vec<f64> {
    let mut c = vec![0.0; n * m];
    for j in 0..m {
        for l in 0..k {
            let blj = b[l + j * k];
            if blj == 0.0 {
                continue;
            }
            for i in 0..n {
                c[i + j * n] += a[i + l * n] * blj;
            }
        }
    }
    c
}

/// c = a'·b — a:(k,n) b:(k,m) → c:(n,m)
#[cfg(not(feature = "lapack-ffi"))]
fn matmul_tn(a: &[f64], b: &[f64], n: usize, k: usize, m: usize) -> Vec<f64> {
    // c = a'·b — column-major. a^T is n×k with row stride k... expressed
    // directly through dgemm strides: (a^T) row i col l = a[l + i*k] —
    // treat a^T as n×k matrix with row stride k, col stride 1
    let mut c = vec![0.0; n * m];
    for i in 0..n {
        for j in 0..m {
            let mut s = 0.0;
            for l in 0..k {
                s += a[l + i * k] * b[l + j * k];
            }
            c[i + j * n] = s;
        }
    }
    c
}

/// invert a small symmetric matrix in place (gauss-jordan, partial pivot).
/// returns false when singular. column-major n×n.
#[allow(clippy::needless_return)]
pub fn matinv_cm(a: &mut [f64], n: usize) -> bool {
    #[cfg(feature = "lapack-ffi")]
    {
        return lapack::matinv(a, n);
    }
    #[cfg(not(feature = "lapack-ffi"))]
    {
        let mut inv = vec![0.0f64; n * n];
        for i in 0..n {
            inv[i + i * n] = 1.0;
        }
        let mut m = a.to_vec();
        for col in 0..n {
            // pivot
            let mut piv = col;
            for r in col..n {
                if m[r + col * n].abs() > m[piv + col * n].abs() {
                    piv = r;
                }
            }
            if m[piv + col * n].abs() < 1e-30 {
                return false;
            }
            if piv != col {
                for c in 0..n {
                    m.swap(col + c * n, piv + c * n);
                    inv.swap(col + c * n, piv + c * n);
                }
            }
            let d = m[col + col * n];
            for c in 0..n {
                m[col + c * n] /= d;
                inv[col + c * n] /= d;
            }
            for r in 0..n {
                if r == col {
                    continue;
                }
                let f = m[r + col * n];
                if f == 0.0 {
                    continue;
                }
                for c in 0..n {
                    m[r + c * n] -= f * m[col + c * n];
                    inv[r + c * n] -= f * inv[col + c * n];
                }
            }
        }
        a.copy_from_slice(&inv);
        true
    }
}

pub struct FilterOut {
    /// inverse innovation covariance Q⁻¹ (m×m column-major) — for v′Q⁻¹v validation
    pub q_inv: Vec<f64>,
    pub xp: Vec<f64>,
    pub pp: Vec<f64>,
    pub accepted: usize,
    /// indices of accepted measurement rows
    pub iv: Vec<usize>,
}

// fidelity: filter2_ core — measurements pre-filtered to the accepted set by
// the caller (residual_test lands as a separate module); stage-0 semantics:
// flg=0 with zero acceptance means no update, otherwise full Joseph update.
pub fn filter2_update(
    x: &[f64],
    p: &[f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    n: usize,
    m: usize,
) -> Option<FilterOut> {
    if m == 0 {
        return None;
    }
    // fidelity: upstream filter2 first compacts the state vector to
    // x[i] != 0 && P[i,i] > 0. Zero-valued not-yet-initialized ionosphere or
    // ambiguity states can still carry variance/covariance; including them in
    // the full dense update lets that covariance leak corrections into states
    // upstream deliberately leaves untouched, and feeds back into the active
    // covariance. Compact here and scatter the update back below.
    let mut ix = Vec::new();
    for i in 0..n {
        if x[i] != 0.0 && p[i + i * n] > 0.0 {
            ix.push(i);
        }
    }
    if ix.is_empty() {
        return None;
    }
    let nc = ix.len();
    let mut xc = vec![0.0; nc];
    let mut pc = vec![0.0; nc * nc];
    let mut hc = vec![0.0; nc * m];
    for (ci, &oi) in ix.iter().enumerate() {
        xc[ci] = x[oi];
        for (cj, &oj) in ix.iter().enumerate() {
            pc[ci + cj * nc] = p[oi + oj * n];
        }
        for row in 0..m {
            hc[ci + row * nc] = h[oi + row * n];
        }
    }
    let compact = filter2_update_dense(&xc, &pc, &hc, v, r, nc, m)?;
    let mut xp = x.to_vec();
    let mut pp = p.to_vec();
    for (ci, &oi) in ix.iter().enumerate() {
        xp[oi] = compact.xp[ci];
        for (cj, &oj) in ix.iter().enumerate() {
            pp[oi + oj * n] = compact.pp[ci + cj * nc];
        }
    }
    Some(FilterOut {
        q_inv: compact.q_inv,
        xp,
        pp,
        accepted: m,
        iv: (0..m).collect(),
    })
}

#[allow(clippy::needless_return)]
fn filter2_update_dense(
    x: &[f64],
    p: &[f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    n: usize,
    m: usize,
) -> Option<FilterOut> {
    #[cfg(feature = "lapack-ffi")]
    {
        let (xp, pp, q_inv, _) = lapack::filter_dense(x, p, h, v, r, n, m)?;
        return Some(FilterOut {
            q_inv,
            xp,
            pp,
            accepted: m,
            iv: (0..m).collect(),
        });
    }
    #[cfg(not(feature = "lapack-ffi"))]
    {
        // F = P·H  (P n×n, H n×m column-major as upstream)
        let f = matmul(p, h, n, n, m);
        // Q = H'·F + R — H'·F is m×m: use tn form
        let mut q = matmul_tn(h, &f, m, n, m);
        for i in 0..m * m {
            q[i] += r[i];
        }
        if !matinv_cm(&mut q, m) {
            return None;
        }
        // K = F·Q^-1
        let k_gain = matmul(&f, &q, n, m, m);
        // xp = x + K·v
        let kv = matmul(&k_gain, v, n, m, 1);
        let xp: Vec<f64> = x.iter().zip(kv.iter()).map(|(a, b)| a + b).collect();
        // A = I - K·H' — cache-friendly: amat columns accumulated per outer product
        let mut amat = vec![0.0f64; n * n];
        for i in 0..n {
            amat[i + i * n] = 1.0;
        }
        for l in 0..m {
            for j in 0..n {
                let hj = h[j + l * n];
                if hj == 0.0 {
                    continue;
                }
                for i in 0..n {
                    amat[i + j * n] -= k_gain[i + l * n] * hj;
                }
            }
        }
        // Pp = A·P·A' + K·R·K'
        let ap = matmul(&amat, p, n, n, n);
        // (A·P)·A' — c[:,j] = sum_l ap[:,l]·amat[j,l]
        // perf-note: matrixmultiply dgemm measured slower than these naive loops
        // in the VM environment (12-24 experiment) — keep the scalar form
        let mut pp = vec![0.0f64; n * n];
        for j in 0..n {
            for l in 0..n {
                let a2 = amat[j + l * n];
                if a2 == 0.0 {
                    continue;
                }
                for i in 0..n {
                    pp[i + j * n] += ap[i + l * n] * a2;
                }
            }
        }
        // K·R·K' — same outer-product form
        let kr = matmul(&k_gain, r, n, m, m);
        for j in 0..n {
            for l in 0..m {
                let kg = k_gain[j + l * n];
                if kg == 0.0 {
                    continue;
                }
                for i in 0..n {
                    pp[i + j * n] += kr[i + l * n] * kg;
                }
            }
        }
        Some(FilterOut {
            q_inv: q,
            xp,
            pp,
            accepted: m,
            iv: (0..m).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_update() {
        // n=1 state, m=1 measurement: x=1 P=1, H=1, v=2, R=1
        // K = 1/(1+1) = 0.5, xp = 2, Pp = (1-0.5)²·1 + 0.5²·1 = 0.5
        let out = filter2_update(&[1.0], &[1.0], &[1.0], &[2.0], &[1.0], 1, 1).unwrap();
        assert!((out.xp[0] - 2.0).abs() < 1e-12, "xp {}", out.xp[0]);
        assert!((out.pp[0] - 0.5).abs() < 1e-12, "pp {}", out.pp[0]);
    }

    #[test]
    fn zero_state_with_covariance_stays_unupdated() {
        // fidelity: upstream filter2 compaction. State 1 is active; state 2 is
        // zero but covaries with it. The compact update must not invent a
        // correction in the zero state, however strong that covariance is.
        let x = [1.0, 0.0];
        let p = [1.0, 0.9, 0.9, 1.0];
        let h = [1.0, 0.0];
        let out = filter2_update(&x, &p, &h, &[2.0], &[1.0], 2, 1).unwrap();
        assert_eq!(out.xp[1], 0.0);
        assert!((out.xp[0] - 2.0).abs() < 1e-12);
    }

    #[test]
    fn matinv_identity() {
        let mut a = vec![1.0, 0.0, 0.0, 1.0];
        assert!(matinv_cm(&mut a, 2));
        assert!((a[0] - 1.0).abs() < 1e-12 && (a[3] - 1.0).abs() < 1e-12);
    }

    #[test]
    fn residual_component_threshold_rejects_and_low_count_chi_is_100() {
        let vflg = [1u32 << 8];
        let v = [3.0];
        let q = [1.0];
        let out = residual_test(
            &vflg,
            &v,
            &q,
            1,
            30.0,
            [2.0, 3.0, 3.0, 0.0, 5.0],
            3,
            &crate::state::CHISQR,
            3,
            |_, _| true,
        );
        assert!(out.iv.is_empty());
        assert_eq!(out.rejected_phase, vec![(0, 0)]);
        assert_eq!(out.chisq, 100.0);
    }

    #[test]
    fn residual_multifrequency_validation_rejects_both_slots() {
        let vflg = [(1u32 << 8), (1u32 << 8) | 1];
        let v = [0.0, 2.0];
        let q = [1.0, 0.0, 0.0, 1.0];
        let out = residual_test(
            &vflg,
            &v,
            &q,
            2,
            30.0,
            [30.0, 3.0, 3.0, 0.0, 5.0],
            3,
            &crate::state::CHISQR,
            3,
            |_, _| true,
        );
        assert!(out.iv.is_empty());
        assert!(out.rejected_phase.contains(&(0, 0)));
        assert!(out.rejected_phase.contains(&(0, 1)));
        assert_eq!(out.dispersive_rej, vec![(0, 0), (0, 1)]);
    }

    #[test]
    fn residual_low_carrier_retention_sets_chi_100() {
        let vflg = [1u32 << 8, 2u32 << 8, 3u32 << 8];
        let v = [0.0; 3];
        let mut q = vec![0.0; 9];
        q[0] = 1.0;
        q[4] = 1.0;
        q[8] = 1.0;
        let out = residual_test(
            &vflg,
            &v,
            &q,
            3,
            30.0,
            [30.0, 0.0, 0.0, 0.0, 5.0],
            3,
            &crate::state::CHISQR,
            3,
            |sat, _| sat == 0,
        );
        assert_eq!(out.iv.len(), 1);
        assert_eq!(out.chisq, 100.0);
    }
}

// ---------------------------------------------------------------------------
// fidelity: residual_test — measurement rejection before the update.
// per-measurement innovation gate v² < Q_ii·inno², plus the chi-square
// aggregate over accepted phase measurements. returns accepted row indices
// and the normalized chi-square

pub struct ResidTestOut {
    pub iv: Vec<usize>,
    pub chisq: f64,
    /// vsat clearing per (sat-1, freq) — caller mirrors into tracking state
    pub rejected_phase: Vec<(usize, usize)>,
    /// slots rejected by the multi-frequency dispersive/non-dispersive gates;
    /// upstream increments ssat.rejc only for this rejection family
    pub dispersive_rej: Vec<(usize, usize)>,
}

#[allow(clippy::too_many_arguments)]
pub fn residual_test(
    vflg: &[u32],
    v: &[f64],
    q: &[f64],
    m: usize,
    maxinno: f64,
    maxinno_ext: [f64; 5],
    nf: usize,
    chisqr_table: &[f64],
    np: usize,
    phase_vsat_ok: impl Fn(usize, usize) -> bool,
) -> ResidTestOut {
    // fidelity: upstream per-component rejection thresholds. rejionno1/2/3
    // override the scalar maxinno fallback independently.
    let inno0 = if maxinno_ext[0] > 0.0 {
        maxinno_ext[0]
    } else {
        maxinno
    };
    let inno1 = if maxinno_ext[1] > 0.0 {
        maxinno_ext[1]
    } else {
        maxinno
    };
    let inno2 = if maxinno_ext[2] > 0.0 {
        maxinno_ext[2]
    } else {
        maxinno
    };
    let clight = 299_792_458.0;
    let lam_carr = [
        clight / 1.57542e9,
        clight / 1.22760e9,
        clight / 1.17645e9,
        clight / 1.27875e9,
        clight / 1.20714e9,
        clight / 1.191795e9,
    ];
    let mut resc = vec![0.0f64; 300 * nf];
    let mut resp = vec![0.0f64; 300 * nf];
    let mut cnt2 = 0usize;
    for i in 0..m {
        let sat2 = ((vflg[i] >> 8) & 0xFF) as usize;
        let ty = ((vflg[i] >> 4) & 0xF) as usize;
        let freq = (vflg[i] & 0xF) as usize;
        if ty == 0 && (1..=300).contains(&sat2) && freq < nf {
            resc[(sat2 - 1) * nf + freq] = v[i];
            resp[(sat2 - 1) * nf + freq] = q[i + i * m];
            cnt2 += 1;
        }
    }
    let frat = 1.57542e9 / 1.22760e9;
    let mut dispersive_rej: Vec<(usize, usize)> = Vec::new();
    for si in 0..300 {
        for k in 1..nf {
            let qi = 0usize;
            let qj = k;
            if resp[si * nf + qi] == 0.0 || resp[si * nf + qj] == 0.0 {
                continue;
            }
            let gamma = (lam_carr[qj] * lam_carr[qj]) / (lam_carr[qi] * lam_carr[qi]);
            let v0 = resc[si * nf + qi];
            let v1 = resc[si * nf + qj];
            let q0 = resp[si * nf + qi];
            let q1 = resp[si * nf + qj];
            let vvf = frat * (v0 - v1) / (1.0 - gamma);
            let vv0 = (gamma * v0 - v1) / (gamma - 1.0);
            let sig2 = q0.max(q1);
            if (inno1 > 0.0 && vvf * vvf > inno1 * inno1 * sig2)
                || (inno2 > 0.0 && vv0 * vv0 > inno2 * inno2 * sig2)
            {
                dispersive_rej.push((si, qi));
                dispersive_rej.push((si, qj));
            }
        }
    }
    let mut iv = Vec::new();
    let mut vv = 0.0;
    let mut cnt = 0usize;
    let mut rejected_phase = Vec::new();
    for i in 0..m {
        let sat2 = ((vflg[i] >> 8) & 0xFF) as usize;
        let ty = ((vflg[i] >> 4) & 0xF) as usize;
        let freq = (vflg[i] & 0xF) as usize;
        let qdiag = q[i + i * m];
        let pass = qdiag == 0.0 || inno0 == 0.0 || v[i] * v[i] < qdiag * inno0 * inno0;
        if pass {
            if ty == 0 {
                if !phase_vsat_ok(sat2 - 1, freq) {
                    continue;
                }
                if dispersive_rej.contains(&(sat2 - 1, freq)) {
                    rejected_phase.push((sat2 - 1, freq));
                    continue;
                }
                vv += v[i] * v[i] / qdiag;
                cnt += 1;
            }
            iv.push(i);
        } else if ty == 0 {
            rejected_phase.push((sat2 - 1, freq));
        }
    }
    let chisq = if cnt > np {
        vv / chisqr_table[cnt - np - 1].max(1e-30)
    } else if (cnt as f64 / cnt2.max(1) as f64) < 0.5 {
        100.0
    } else {
        0.0
    };
    if std::env::var("CHI0_DEBUG").is_ok() {
        eprintln!("chi0 cnt={} np={} vv={:.3} chisq={:.4}", cnt, np, vv, chisq);
    }
    ResidTestOut {
        iv,
        chisq,
        rejected_phase,
        dispersive_rej,
    }
}

// fidelity: filter2_ row selection — rebuild v/H/R over the accepted subset
pub fn select_rows(
    v: &[f64],
    h: &[f64],
    r: &[f64],
    iv: &[usize],
    n: usize,
    m: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let k = iv.len();
    let mut v2 = vec![0.0; k];
    let mut h2 = vec![0.0; n * k];
    let mut r2 = vec![0.0; k * k];
    for (a, &i) in iv.iter().enumerate() {
        v2[a] = v[i];
        for row in 0..n {
            h2[row + a * n] = h[row + i * n];
        }
        for (b, &j) in iv.iter().enumerate() {
            r2[a + b * k] = r[i + j * m];
        }
    }
    (v2, h2, r2)
}

#[cfg(test)]
mod matrix_golden_tests {
    use crate::filter::filter2_update;

    /// golden: numpy reference for a 3-state 2-measurement update — verifies
    /// the matmul layout conventions, gain formation, and Joseph covariance
    /// end to end. values in the ledger 2026-12-19 session.
    #[test]
    fn filter2_matches_numpy_reference() {
        let x = vec![1.0, 2.0, 3.0];
        // column-major symmetric P
        let p = vec![
            4.0, 0.5, 0.0, // col 0
            0.5, 2.0, 0.1, // col 1
            0.0, 0.1, 1.0, // col 2
        ];
        // column-per-measurement H (n×m): meas0 = states 0+1, meas1 = state 2
        let h = vec![
            1.0, 1.0, 0.0, // meas0 column
            0.0, 0.0, 1.0, // meas1 column
        ];
        let v = vec![0.5, -0.3];
        let r = vec![0.25, 0.0, 0.0, 0.09];
        let out = filter2_update(&x, &p, &h, &v, &r, 3, 2).expect("update");
        let exp_xp = [1.327843, 2.153944, 2.725372];
        for i in 0..3 {
            assert!(
                (out.xp[i] - exp_xp[i]).abs() < 1e-5,
                "xp[{i}]={} exp {}",
                out.xp[i],
                exp_xp[i]
            );
        }
        let exp_diag = [1.203358, 1.133988, 0.082559];
        for i in 0..3 {
            assert!(
                (out.pp[i + i * 3] - exp_diag[i]).abs() < 1e-5,
                "pp[{i},{i}]={} exp {}",
                out.pp[i + i * 3],
                exp_diag[i]
            );
        }
        assert!(
            (out.pp[0 + 1 * 3] - (-1.047989)).abs() < 1e-4,
            "pp01={}",
            out.pp[0 + 1 * 3]
        );
    }
}
