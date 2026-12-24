//! LAPACK/BLAS-backed matrix estimation routines.
//! fidelity: src/core/mrtk_mat.c LAPACK branch.

type LapackInt = i32;

extern "C" {
    fn dgemm_(
        transa: *const u8,
        transb: *const u8,
        m: *const LapackInt,
        n: *const LapackInt,
        k: *const LapackInt,
        alpha: *const f64,
        a: *const f64,
        lda: *const LapackInt,
        b: *const f64,
        ldb: *const LapackInt,
        beta: *const f64,
        c: *mut f64,
        ldc: *const LapackInt,
    );
    fn dgetrf_(
        m: *const LapackInt,
        n: *const LapackInt,
        a: *mut f64,
        lda: *const LapackInt,
        ipiv: *mut LapackInt,
        info: *mut LapackInt,
    );
    fn dgetri_(
        n: *const LapackInt,
        a: *mut f64,
        lda: *const LapackInt,
        ipiv: *const LapackInt,
        work: *mut f64,
        lwork: *const LapackInt,
        info: *mut LapackInt,
    );
}

/// C=alpha*op(A)*op(B)+beta*C with upstream matmul's BLAS leading dimensions.
/// All matrices are column-major. `tr` is the two-byte upstream transpose flag.
#[allow(clippy::too_many_arguments)]
pub fn matmul(
    tr: &[u8; 2],
    n: usize,
    k: usize,
    m: usize,
    alpha: f64,
    a: &[f64],
    b: &[f64],
    beta: f64,
    c: &mut [f64],
) {
    if n == 0 || k == 0 || m == 0 {
        return;
    }
    let lda = if tr[0] == b'T' { m.max(1) } else { n.max(1) };
    let ldb = if tr[1] == b'T' { k.max(1) } else { m.max(1) };
    let ldc = n.max(1);
    let (ni, ki, mi) = (n as LapackInt, k as LapackInt, m as LapackInt);
    let (ldai, ldbi, ldci) = (lda as LapackInt, ldb as LapackInt, ldc as LapackInt);
    unsafe {
        dgemm_(
            tr.as_ptr(),
            tr.as_ptr().add(1),
            &ni,
            &ki,
            &mi,
            &alpha,
            a.as_ptr(),
            &ldai,
            b.as_ptr(),
            &ldbi,
            &beta,
            c.as_mut_ptr(),
            &ldci,
        );
    }
}

/// In-place inverse by upstream matinv's dgetrf+dgetri sequence.
pub fn matinv(a: &mut [f64], n: usize) -> Result<(), LapackInt> {
    let ni = n as LapackInt;
    let lwork = (n * 16) as LapackInt;
    let mut ipiv = vec![0 as LapackInt; n];
    let mut work = vec![0.0; n * 16];
    let mut info = 0 as LapackInt;
    unsafe {
        dgetrf_(&ni, &ni, a.as_mut_ptr(), &ni, ipiv.as_mut_ptr(), &mut info);
        if info == 0 {
            dgetri_(
                &ni,
                a.as_mut_ptr(),
                &ni,
                ipiv.as_ptr(),
                work.as_mut_ptr(),
                &lwork,
                &mut info,
            );
        }
    }
    if info == 0 {
        Ok(())
    } else {
        Err(info)
    }
}

/// Weighted least-squares normal-equation solve.
/// fidelity: mrtk_mat.c lsq — Ay=A*y, Q=A*A', Q inverse, x=Q^-1*Ay.
/// `a` is the transpose of the weighted design matrix in column-major order
/// (n parameters x m measurements), matching upstream.
pub fn lsq(a: &[f64], y: &[f64], n: usize, m: usize) -> Option<(Vec<f64>, Vec<f64>)> {
    if m < n {
        return None;
    }
    let mut ay = vec![0.0; n];
    matmul(b"NN", n, 1, m, 1.0, a, y, 0.0, &mut ay);
    let mut q = vec![0.0; n * n];
    matmul(b"NT", n, n, m, 1.0, a, a, 0.0, &mut q);
    matinv(&mut q, n).ok()?;
    let mut x = vec![0.0; n];
    matmul(b"NN", n, 1, n, 1.0, &q, &ay, 0.0, &mut x);
    Some((x, q))
}

#[cfg(test)]
mod tests {
    #[test]
    fn lsq_matches_upstream_lapack_within_kernel_roundoff() {
        let n = 4;
        let m = 7;
        let mut a = vec![0.0; n * m];
        for j in 0..m {
            for i in 0..n {
                a[i + j * n] = (((i + 3) * (j + 5)) % 11) as f64 * 0.373 + (i + 1) as f64 * 0.117
                    - (j + 1) as f64 * 0.031
                    + if i == j { 0.71 } else { 0.0 }
                    + if i * j == 4 { 0.19 } else { 0.0 };
            }
        }
        let y: Vec<f64> = (0..m)
            .map(|j| {
                let jf = j as f64;
                (if j % 2 != 0 { -1.0 } else { 1.0 }) * (1.37 + 0.173 * jf) + 0.031 * jf * jf
            })
            .collect();
        let (x, q) = super::lsq(&a, &y, n, m).unwrap();
        // The upstream bitwise oracle is exact on the development host, but
        // OpenBLAS selects different vectorized dgemm kernels by host CPU in
        // GitHub Actions. Those kernels legitimately reorder fused operations
        // by a few ulps, so the portable regression bound is kernel roundoff
        // rather than one bit pattern. Direct oracle x (host bit patterns
        // bfacf277ce2b3040, bfe27f435bed4afc, bfe605615c13b694,
        // 3ff23dde6bec9044) is reproduced here within 3.3e-15 on both hosts.
        let x_oracle = [
            f64::from_bits(0xbfacf277ce2b3040),
            f64::from_bits(0xbfe27f435bed4afc),
            f64::from_bits(0xbfe605615c13b694),
            f64::from_bits(0x3ff23dde6bec9044),
        ];
        for (actual, expected) in x.iter().zip(x_oracle) {
            assert!(
                (actual - expected).abs() <= 1e-13,
                "x roundoff divergence {actual:e} vs {expected:e}"
            );
        }
        let q_oracle_bits = [
            0x3fcdf3e99582ec48,
            0x3fbeb7152ca8d461,
            0xbfc6cc8d2798f617,
            0xbfc5ad4c15dbc1d4,
            0x3fbeb7152ca8d456,
            0x3fd302615fd9fdd8,
            0xbfcdedf266e16f75,
            0xbfc8f0d6101de2ac,
            0xbfc6cc8d2798f612,
            0xbfcdedf266e16f76,
            0x3fd359baf9a3ba9c,
            0x3fc2f70ad9a2130f,
            0xbfc5ad4c15dbc1d0,
            0xbfc8f0d6101de2ae,
            0x3fc2f70ad9a2130f,
            0x3fcbb6f7212234ec,
        ];
        for (actual, bits) in q.iter().zip(q_oracle_bits) {
            let expected = f64::from_bits(bits);
            let tol = 1e-12 * expected.abs().max(1.0);
            assert!(
                (actual - expected).abs() <= tol,
                "Q roundoff divergence {actual:e} vs {expected:e}"
            );
        }
    }
}
