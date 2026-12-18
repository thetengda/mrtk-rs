//! Integer least-square estimation (LAMBDA/MLAMBDA).
//! fidelity: src/pos/mrtk_lambda.c — LD factorization, lambda reduction,
//! mlambda bootstrapped search. Matrices are column-major (same as upstream).

const LOOPMAX: usize = 10000;

fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}
fn sgn(x: f64) -> f64 {
    if x <= 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// LD factorization (Q=L'*diag(D)*L). fidelity: LD (mrtk_lambda.c:40-68)
fn ld(n: usize, q: &[f64], l: &mut [f64], d: &mut [f64]) -> i32 {
    let mut a = q.to_vec();
    for i in (0..n).rev() {
        d[i] = a[i + i * n];
        if d[i] <= 0.0 {
            return -1;
        }
        let aa = d[i].sqrt();
        for j in 0..=i {
            l[i + j * n] = a[i + j * n] / aa;
        }
        for j in 0..i {
            for k in 0..=j {
                a[j + k * n] -= l[i + k * n] * l[i + j * n];
            }
        }
        for j in 0..=i {
            l[i + j * n] /= l[i + i * n];
        }
    }
    0
}

/// integer gauss transformation. fidelity: gauss (mrtk_lambda.c:70-84)
fn gauss(n: usize, l: &mut [f64], z: &mut [f64], i: usize, j: usize) {
    let mu = round(l[i + j * n]) as i32;
    if mu != 0 {
        for k in i..n {
            l[k + n * j] -= mu as f64 * l[k + i * n];
        }
        for k in 0..n {
            z[k + n * j] -= mu as f64 * z[k + i * n];
        }
    }
}

/// permutations. fidelity: perm (mrtk_lambda.c:86-110)
fn perm(n: usize, l: &mut [f64], d: &mut [f64], j: usize, del: f64, z: &mut [f64]) {
    let eta = d[j] / del;
    let lam = d[j + 1] * l[j + 1 + j * n] / del;
    d[j] = eta * d[j + 1];
    d[j + 1] = del;
    for k in 0..j {
        let a0 = l[j + k * n];
        let a1 = l[j + 1 + k * n];
        l[j + k * n] = -l[j + 1 + j * n] * a0 + a1;
        l[j + 1 + k * n] = eta * a0 + lam * a1;
    }
    l[j + 1 + j * n] = lam;
    for k in (j + 2)..n {
        l.swap(k + j * n, k + (j + 1) * n);
    }
    for k in 0..n {
        z.swap(k + j * n, k + (j + 1) * n);
    }
}

/// lambda reduction (z=Z'*a, Qz=Z'*Q*Z=L'*diag(D)*L). fidelity: reduction (mrtk_lambda.c:112-132)
fn reduction(n: usize, l: &mut [f64], d: &mut [f64], z: &mut [f64]) {
    let mut j = n as i32 - 2;
    let mut k = n as i32 - 2;
    while j >= 0 {
        if j <= k {
            for i in (j + 1) as usize..n {
                gauss(n, l, z, i, j as usize);
            }
        }
        let ju = j as usize;
        let del = d[ju] + l[ju + 1 + ju * n] * l[ju + 1 + ju * n] * d[ju + 1];
        if del + 1e-6 < d[ju + 1] {
            perm(n, l, d, ju, del, z);
            k = j;
            j = n as i32 - 2;
        } else {
            j -= 1;
        }
    }
}

/// mlambda search. fidelity: search (mrtk_lambda.c:134-210)
fn search(
    n: usize,
    m: usize,
    l: &[f64],
    d: &[f64],
    zs: &[f64],
    zn: &mut [f64],
    s: &mut [f64],
) -> i32 {
    let mut smat = vec![0.0f64; n * n];
    let mut dist = vec![0.0f64; n];
    let mut zb = vec![0.0f64; n];
    let mut z = vec![0.0f64; n];
    let mut step = vec![0.0f64; n];
    let mut nn = 0usize;
    let mut imax = 0usize;
    let mut maxdist = 1e99f64;

    let mut k = n - 1;
    dist[k] = 0.0;
    zb[k] = zs[k];
    z[k] = round(zb[k]);
    let mut y = zb[k] - z[k];
    step[k] = sgn(y);
    let mut c = 0;
    while c < LOOPMAX {
        c += 1;
        let newdist = dist[k] + y * y / d[k];
        if newdist < maxdist {
            if k != 0 {
                k -= 1;
                dist[k] = newdist;
                for i in 0..=k {
                    smat[k + i * n] =
                        smat[k + 1 + i * n] + (z[k + 1] - zb[k + 1]) * l[k + 1 + i * n];
                }
                zb[k] = zs[k] + smat[k + k * n];
                z[k] = round(zb[k]);
                y = zb[k] - z[k];
                step[k] = sgn(y);
            } else {
                if nn < m {
                    if nn == 0 || newdist > s[imax] {
                        imax = nn;
                    }
                    for i in 0..n {
                        zn[i + nn * n] = z[i];
                    }
                    s[nn] = newdist;
                    nn += 1;
                } else {
                    if newdist < s[imax] {
                        for i in 0..n {
                            zn[i + imax * n] = z[i];
                        }
                        s[imax] = newdist;
                        imax = 0;
                        for i in 0..m {
                            if s[imax] < s[i] {
                                imax = i;
                            }
                        }
                    }
                    maxdist = s[imax];
                }
                z[0] += step[0];
                y = zb[0] - z[0];
                step[0] = -step[0] - sgn(step[0]);
            }
        } else {
            if k == n - 1 {
                break;
            }
            k += 1;
            z[k] += step[k];
            y = zb[k] - z[k];
            step[k] = -step[k] - sgn(step[k]);
        }
    }
    // sort by s (selection sort same as upstream)
    for i in 0..m.saturating_sub(1) {
        for j in (i + 1)..m {
            if s[i] < s[j] {
                continue;
            }
            s.swap(i, j);
            for k in 0..n {
                zn.swap(k + i * n, k + j * n);
            }
        }
    }
    if c >= LOOPMAX {
        return -1;
    }
    0
}

/// integer least-square estimation. fidelity: lambda (mrtk_lambda.c:212-256)
/// a: float params (n), q: covariance (n*n col-major), f: fixed solutions out (n*m),
/// s: squared residuals out (m). returns 0 ok.
pub fn lambda(n: usize, m: usize, a: &[f64], q: &[f64], f: &mut [f64], s: &mut [f64]) -> i32 {
    if n == 0 || m == 0 {
        return -1;
    }
    let mut l = vec![0.0f64; n * n];
    let mut d = vec![0.0f64; n];
    let mut z = vec![0.0f64; n * n];
    for i in 0..n {
        z[i + i * n] = 1.0;
    }
    let mut zv = vec![0.0f64; n];
    let mut e = vec![0.0f64; n * m];

    if ld(n, q, &mut l, &mut d) != 0 {
        return -1;
    }
    reduction(n, &mut l, &mut d, &mut z);
    // z = Z'*a (column-major z)
    for i in 0..n {
        let mut acc = 0.0;
        for j in 0..n {
            acc += z[j + i * n] * a[j];
        }
        zv[i] = acc;
    }
    if search(n, m, &l, &d, &zv, &mut e, s) != 0 {
        return -1;
    }
    solve_t(&z, &e, n, m, f);
    0
}

/// fidelity: solve("T", Z, E) — upstream is a general LU solve of Z' F = E
/// (dgetrf/dgetrs), not a triangular substitution. Implemented via the
/// mrtk-core LU inverse: F = inv(Z)' E.
fn solve_t(z: &[f64], e: &[f64], n: usize, m: usize, f: &mut [f64]) {
    let mut zm = mrtk_core::linalg::Mat::from_col_major(n, n, z.to_vec());
    mrtk_core::linalg::matinv(&mut zm).expect("lambda Z inversion");
    for col in 0..m {
        for i in 0..n {
            let mut acc = 0.0;
            for j in 0..n {
                // (inv')_{ij} = inv_{ji}
                acc += zm.get(j, i) * e[j + col * n];
            }
            f[i + col * n] = acc;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// small well-conditioned case: exact integer answer known.
    #[test]
    fn lambda_exact_integer() {
        // float solution very close to integers [3, -2], identity-ish covariance
        let a = [3.001, -2.002];
        let mut q = vec![0.0; 4];
        q[0] = 0.01;
        q[3] = 0.01; // diag covariance col-major
        let mut f = vec![0.0; 4];
        let mut s = vec![0.0; 2];
        let info = lambda(2, 2, &a, &q, &mut f, &mut s);
        assert_eq!(info, 0);
        assert!((f[0] - 3.0).abs() < 1e-9, "f0 {}", f[0]);
        assert!((f[1] + 2.0).abs() < 1e-9, "f1 {}", f[1]);
        assert!(s[0] < s[1], "ratio ordering");
    }

    /// correlated covariance: reduction must rotate. answer still integers.
    #[test]
    fn lambda_correlated() {
        let a = [5.4, 2.6];
        // strong positive correlation: the integer best is [5,3] not naive rounding
        let q = [1.0, 0.9, 0.9, 1.0];
        let mut f = vec![0.0; 4];
        let mut s = vec![0.0; 2];
        let info = lambda(2, 2, &a, &q, &mut f, &mut s);
        assert_eq!(info, 0);
        // verify result is integer-valued
        assert!((f[0].round() - f[0]).abs() < 1e-9);
        assert!((f[1].round() - f[1]).abs() < 1e-9);
        // verify the fixed solution is better than naive rounding in the metric
        let naive = [5.0f64, 3.0];
        let metric = |x: [f64; 2]| {
            let d0 = x[0] - a[0];
            let d1 = x[1] - a[1];
            // inverse of q
            let det = q[0] * q[3] - q[1] * q[2];
            let qi = [q[3] / det, -q[1] / det, -q[2] / det, q[0] / det];
            d0 * (qi[0] * d0 + qi[1] * d1) + d1 * (qi[2] * d0 + qi[3] * d1)
        };
        assert!(metric([f[0], f[1]]) <= metric(naive) + 1e-9);
    }
}
