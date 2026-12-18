//! Small dense column-major linear algebra kernel matching upstream memory order.
//! fidelity: src/core/mrtk_mat.c (MRTKLIB develop @ b9bf8206, embedded non-LAPACK variants)

use crate::MrtkError;

/// Column-major dense matrix (upstream mat() memory order: element (i,j) at data[i + j*rows]).
#[derive(Debug, Clone, PartialEq)]
pub struct Mat {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<f64>,
}

impl Mat {
    pub fn zeros(rows: usize, cols: usize) -> Mat {
        Mat {
            rows,
            cols,
            data: vec![0.0; rows * cols],
        }
    }

    pub fn from_col_major(rows: usize, cols: usize, data: Vec<f64>) -> Mat {
        assert_eq!(rows * cols, data.len());
        Mat { rows, cols, data }
    }

    pub fn identity(n: usize) -> Mat {
        let mut m = Mat::zeros(n, n);
        for i in 0..n {
            m.data[i + i * n] = 1.0;
        }
        m
    }

    #[inline]
    pub fn get(&self, i: usize, j: usize) -> f64 {
        self.data[i + j * self.rows]
    }

    #[inline]
    pub fn set(&mut self, i: usize, j: usize, v: f64) {
        self.data[i + j * self.rows] = v;
    }
}

/// C = alpha*op(A)*op(B) + beta*C where op is N (none) or T (transpose).
/// fidelity: matmul embedded variant — same accumulation order as the C loops.
/// The arity is upstream's BLAS-shaped signature, kept 1:1 for port fidelity.
#[allow(clippy::too_many_arguments)]
pub fn matmul(
    tr: &str,
    n: usize,
    k: usize,
    m: usize,
    alpha: f64,
    a: &[f64],
    b: &[f64],
    beta: f64,
    c: &mut [f64],
) {
    let tr = tr.as_bytes();
    let f = if tr[0] == b'N' {
        if tr[1] == b'N' {
            1
        } else {
            2
        }
    } else if tr[1] == b'N' {
        3
    } else {
        4
    };
    for i in 0..n {
        for j in 0..k {
            let mut d = 0.0;
            match f {
                1 => {
                    for x in 0..m {
                        d += a[i + x * n] * b[x + j * m];
                    }
                }
                2 => {
                    for x in 0..m {
                        d += a[i + x * n] * b[j + x * k];
                    }
                }
                3 => {
                    for x in 0..m {
                        d += a[x + i * m] * b[x + j * m];
                    }
                }
                _ => {
                    for x in 0..m {
                        d += a[x + i * m] * b[j + x * k];
                    }
                }
            }
            if beta == 0.0 {
                c[i + j * n] = alpha * d;
            } else {
                c[i + j * n] = alpha * d + beta * c[i + j * n];
            }
        }
    }
}

/// Convenience: product of two matrices with no transpose, returning a new Mat.
pub fn matmul_nn(a: &Mat, b: &Mat) -> Mat {
    assert_eq!(a.cols, b.rows);
    let mut c = Mat::zeros(a.rows, b.cols);
    matmul(
        "NN",
        a.rows,
        b.cols,
        a.cols,
        1.0,
        &a.data,
        &b.data,
        0.0,
        &mut c.data,
    );
    c
}

/// LU decomposition with partial pivoting. fidelity: ludcmp/lubksb embedded variant semantics.
/// Returns row permutation indices; matrix `a` is overwritten with combined L/U.
fn ludcmp(a: &mut [f64], n: usize) -> Option<Vec<usize>> {
    let mut indx: Vec<usize> = (0..n).collect();
    for j in 0..n {
        // find pivot in column j
        let mut big = 0.0;
        let mut imax = j;
        for i in j..n {
            let v = a[i + j * n].abs();
            if v > big {
                big = v;
                imax = i;
            }
        }
        if big == 0.0 {
            return None;
        }
        if imax != j {
            for k in 0..n {
                a.swap(j + k * n, imax + k * n);
            }
            indx.swap(j, imax);
        }
        let piv = a[j + j * n];
        for i in (j + 1)..n {
            a[i + j * n] /= piv;
            let mult = a[i + j * n];
            for k in (j + 1)..n {
                a[i + k * n] -= mult * a[j + k * n];
            }
        }
    }
    Some(indx)
}

#[allow(clippy::needless_range_loop)] // index arithmetic mirrors upstream numeric code
fn lubksb(lu: &[f64], n: usize, indx: &[usize], b: &mut [f64]) {
    // forward substitution with permutation applied
    let mut x = vec![0.0; n];
    for (i, xi) in x.iter_mut().enumerate() {
        *xi = b[indx[i]];
    }
    for i in 0..n {
        let mut s = x[i];
        for k in 0..i {
            s -= lu[i + k * n] * x[k];
        }
        x[i] = s;
    }
    for i in (0..n).rev() {
        let mut s = x[i];
        for k in (i + 1)..n {
            s -= lu[i + k * n] * x[k];
        }
        x[i] = s / lu[i + i * n];
    }
    b.copy_from_slice(&x);
}

/// In-place inverse. fidelity: matinv embedded variant.
pub fn matinv(a: &mut Mat) -> Result<(), MrtkError> {
    let n = a.rows;
    assert_eq!(a.rows, a.cols);
    let mut lu = a.data.clone();
    let indx = ludcmp(&mut lu, n).ok_or(MrtkError::SingularMatrix)?;
    for j in 0..n {
        let mut col = vec![0.0; n];
        col[j] = 1.0;
        lubksb(&lu, n, &indx, &mut col);
        for i in 0..n {
            a.data[i + j * n] = col[i];
        }
    }
    Ok(())
}

/// Solve A x = b for x (A square n x n, b n x k).
pub fn solve(a: &Mat, b: &Mat) -> Result<Mat, MrtkError> {
    let n = a.rows;
    assert_eq!(a.rows, a.cols);
    assert_eq!(b.rows, n);
    let mut lu = a.data.clone();
    let indx = ludcmp(&mut lu, n).ok_or(MrtkError::SingularMatrix)?;
    let mut x = Mat::zeros(n, b.cols);
    for j in 0..b.cols {
        let mut col: Vec<f64> = (0..n).map(|i| b.data[i + j * n]).collect();
        lubksb(&lu, n, &indx, &mut col);
        for i in 0..n {
            x.data[i + j * n] = col[i];
        }
    }
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matmul_nn_matches_hand_computed() {
        // A 2x3 column-major: cols (1,4),(2,5),(3,6) -> rows [[1,2,3],[4,5,6]]
        let a = Mat::from_col_major(2, 3, vec![1.0, 4.0, 2.0, 5.0, 3.0, 6.0]);
        // B 3x2: cols (7,9,11),(8,10,12) -> rows [[7,8],[9,10],[11,12]]
        let b = Mat::from_col_major(3, 2, vec![7.0, 9.0, 11.0, 8.0, 10.0, 12.0]);
        let c = matmul_nn(&a, &b);
        // C(0,0) = 1*7+2*9+3*11 = 58 ; C(1,1) = 4*8+5*10+6*12 = 154
        assert!((c.get(0, 0) - 58.0).abs() < 1e-12);
        assert!((c.get(1, 1) - 154.0).abs() < 1e-12);
    }

    #[test]
    fn matinv_recovers_inverse() {
        // rows [[4,7],[1,2]], det = 8-7 = 1, inverse rows [[2,-7],[-1,4]]
        let mut a = Mat::from_col_major(2, 2, vec![4.0, 1.0, 7.0, 2.0]);
        matinv(&mut a).unwrap();
        assert!((a.get(0, 0) - 2.0).abs() < 1e-12);
        assert!((a.get(0, 1) + 7.0).abs() < 1e-12);
        assert!((a.get(1, 0) + 1.0).abs() < 1e-12);
        assert!((a.get(1, 1) - 4.0).abs() < 1e-12);
    }

    #[test]
    fn matinv_singular_errors() {
        let mut a = Mat::from_col_major(2, 2, vec![1.0, 2.0, 2.0, 4.0]);
        assert!(matinv(&mut a).is_err());
    }

    #[test]
    fn solve_requires_pivoting() {
        // rows [[0,2],[1,3]]: zero pivot forces row swap; x solving [0 2;1 3]x=[4;7] -> x=(1,2)
        let a = Mat::from_col_major(2, 2, vec![0.0, 1.0, 2.0, 3.0]);
        let b = Mat::from_col_major(2, 1, vec![4.0, 7.0]);
        let x = solve(&a, &b).unwrap();
        assert!((x.data[0] - 1.0).abs() < 1e-12, "x0={}", x.data[0]);
        assert!((x.data[1] - 2.0).abs() < 1e-12, "x1={}", x.data[1]);
    }

    #[test]
    fn solve_matches_inverse_product() {
        let a = Mat::from_col_major(3, 3, vec![2.0, 1.0, 3.0, 1.0, 0.0, 1.0, 4.0, 2.0, 1.0]);
        let b = Mat::from_col_major(3, 1, vec![1.0, 2.0, 3.0]);
        let x = solve(&a, &b).unwrap();
        let check = matmul_nn(&a, &x);
        for i in 0..3 {
            assert!((check.data[i] - b.data[i]).abs() < 1e-9);
        }
    }
}
