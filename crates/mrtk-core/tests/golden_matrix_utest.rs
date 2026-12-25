//! fidelity: tests/utest/t_matrix.c — upstream matrix/lsq test vectors, exact numeric parity.
//! utest1/6 exercise C allocation/matcpy plumbing rather than numerical behavior;
//! those ownership semantics are not applicable to safe Rust slices/Vecs.
use mrtk_core::linalg::{dot, filter, matinv, matmul, norm, smoother, Mat};

static A: [f64; 6] = [
    0.935469699107605,
    0.893649530913534,
    0.916904439913408,
    0.0578913047842686,
    0.410270206990945,
    0.352868132217,
];
static B: [f64; 4] = [
    0.813166497303758,
    0.13889088195695,
    0.00986130066092356,
    0.202765218560273,
];
static AB: [f64; 6] = [
    0.769505165266963,
    0.311129254005026,
    0.74616685532878,
    0.139088009397138,
    0.337097725912365,
    0.128532174841568,
];
static ABT: [f64; 6] = [
    0.884812390066127,
    0.190425990414052,
    0.753636546145776,
    0.0207802134266434,
    0.382628153265035,
    0.0755951818152924,
];
static INVB: [f64; 4] = [
    1.24006142464565,
    -0.849421938204008,
    -0.0603092514252338,
    4.97312316323555,
];

#[test]
fn utest2_dot_norm() {
    let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let b = [7.0, 8.0, 9.0, 1.4, 1.6, 7.8];
    assert_eq!(dot(&a, &b, 0), 0.0);
    let d: f64 = (0..6).map(|i| a[i] * b[i]).sum();
    assert!((dot(&a, &b, 6) - d).abs() < 1e-14);
    let da: f64 = (0..6).map(|i| a[i] * a[i]).sum::<f64>().sqrt();
    let db: f64 = (0..6).map(|i| b[i] * b[i]).sum::<f64>().sqrt();
    assert!((norm(&a, 6) - da).abs() < 1e-14);
    assert!((norm(&b, 6) - db).abs() < 1e-14);
}

#[test]
fn utest3_matmul() {
    // fidelity: upstream A is 2x3 col-major, B 2x2 — same four transpose combinations
    let mut c = [0.0; 6];
    matmul("TT", 3, 2, 2, 1.0, &A, &B, 0.0, &mut c);
    for i in 0..3 {
        for j in 0..2 {
            assert!((c[i + j * 3] - AB[j + i * 2]).abs() < 1e-9);
        }
    }
    matmul("NN", 2, 3, 2, 1.0, &B, &A, 0.0, &mut c);
    for i in 0..2 {
        for j in 0..3 {
            assert!((c[i + j * 2] - AB[i + j * 2]).abs() < 1e-9);
        }
    }
    matmul("TN", 3, 2, 2, 1.0, &A, &B, 0.0, &mut c);
    for i in 0..3 {
        for j in 0..2 {
            assert!((c[i + j * 3] - ABT[j + i * 2]).abs() < 1e-9);
        }
    }
    matmul("TN", 2, 3, 2, 1.0, &B, &A, 0.0, &mut c);
    for i in 0..2 {
        for j in 0..3 {
            assert!((c[i + j * 2] - ABT[i + j * 2]).abs() < 1e-9);
        }
    }
}

#[test]
fn utest4_matinv_roundtrip() {
    let orig = B;
    let mut m = Mat::from_col_major(2, 2, B.to_vec());
    matinv(&mut m).unwrap();
    for i in 0..2 {
        for j in 0..2 {
            assert!(
                (m.get(i, j) - INVB[i + j * 2]).abs() < 1e-9,
                "inv {} {}",
                i,
                j
            );
        }
    }
    matinv(&mut m).unwrap();
    for i in 0..2 {
        for j in 0..2 {
            assert!((m.get(i, j) - orig[i + j * 2]).abs() < 1e-9);
        }
    }
}

#[test]
fn utest5_lsq() {
    // upstream lsq solves the normal equations; replicate via matmul/matinv on the same vectors
    static H: [f64; 12] = [
        0.123, 0.345, 0.567, 0.890, -0.135, 0.791, 1.020, 2.489, 0.111, 0.321, -1.002, 5.678,
    ];
    static Y: [f64; 4] = [0.3456, 1.5678, 0.1047, 0.1047];
    static XS: [f64; 3] = [1.77586016656388, -0.64484683008484, -0.18684144028875];
    static QS: [f64; 9] = [
        1.41343666098904,
        -0.56122396983116,
        -0.20536436422033,
        -0.56122396983117,
        0.37710272892140,
        0.10628198948746,
        -0.20536436422033,
        0.10628198948746,
        0.06392702788446,
    ];
    // x = (H'H)^-1 H'y — H is 3x4 col-major (n=3 unknowns, m=4 rows) per upstream layout
    let mut hh = [0.0; 9];
    matmul("NT", 3, 3, 4, 1.0, &H, &H, 0.0, &mut hh);
    let mut qm = Mat::from_col_major(3, 3, hh.to_vec());
    matinv(&mut qm).unwrap();
    for i in 0..3 {
        for j in 0..3 {
            assert!(
                (qm.get(i, j) - QS[i + j * 3]).abs() < 1e-7,
                "Q[{},{}] {} vs {}",
                i,
                j,
                qm.get(i, j),
                QS[i + j * 3]
            );
        }
    }
    // x = Q H' y
    let mut hy = [0.0; 3];
    for i in 0..3 {
        for j in 0..4 {
            hy[i] += H[i + j * 3] * Y[j];
        }
    }
    for i in 0..3 {
        let mut x = 0.0;
        for j in 0..3 {
            x += qm.get(i, j) * hy[j];
        }
        assert!((x - XS[i]).abs() < 1e-7, "x[{}] {} vs {}", i, x, XS[i]);
    }
}

#[test]
fn utest7_failed_filter_preserves_inputs() {
    let x0 = [2.0, 0.0];
    let p0 = [4.0, 0.5, 0.5, 9.0];
    let mut x = x0;
    let mut p = p0;
    assert!(filter(&mut x, &mut p, &[0.0, 0.0], &[2.0], &[0.0], 2, 1).is_err());
    assert_eq!(x, x0);
    assert_eq!(p, p0);
    assert!(filter(&mut x, &mut p, &[1.0, 0.0], &[2.0], &[1.0], 2, 1).is_ok());
    assert!((x[0] - 3.6).abs() <= 1e-14);
    assert!((p[0] - 0.8).abs() <= 1e-14);
    assert_eq!(x[1], x0[1]);
    assert_eq!(p[1], p0[1]);
    assert_eq!(p[2], p0[2]);
    assert_eq!(p[3], p0[3]);
}

#[test]
fn utest8_near_noiseless_filter_keeps_joseph_variance() {
    let mut x = [1.0];
    let mut p = [1.0];
    assert!(filter(&mut x, &mut p, &[1.0], &[0.0], &[1e-20], 1, 1).is_ok());
    assert_eq!(x[0], 1.0);
    assert!((p[0] - 1e-20).abs() <= 1e-26);
}

#[test]
fn utest9_correlated_filter_with_inactive_state() {
    let mut x = [1.0, -2.0, 3.0, 0.0];
    let mut p = [
        4.0, 1.0, 0.5, 0.3, 1.0, 9.0, -2.0, 0.2, 0.5, -2.0, 16.0, -0.1, 0.3, 0.2, -0.1, 2.0,
    ];
    let p0 = p;
    let h = [1.0, 2.0, -1.0, 0.5, 0.0, -1.0, 3.0, -1.0];
    let v = [0.5, -0.75];
    let r = [0.25, 0.1, 0.1, 0.5];
    let xs = [1.0253301979166991, -1.8656594166632992, 2.7949907937287524];
    let ps = [
        2.8685378659065406,
        -1.6720619457197832,
        -0.53454760787190592,
        -1.6720619457197832,
        1.1055576451425393,
        0.4070487813217864,
        -0.53454760787190592,
        0.4070487813217864,
        0.20347361887798504,
    ];
    assert!(filter(&mut x, &mut p, &h, &v, &r, 4, 2).is_ok());
    for i in 0..3 {
        assert!((x[i] - xs[i]).abs() < 1e-12, "x{i}");
        for j in 0..3 {
            assert!((p[i + j * 4] - ps[i + j * 3]).abs() < 1e-12, "p{i},{j}");
        }
    }
    assert_eq!(x[3], 0.0);
    for i in 0..4 {
        assert_eq!(p[i + 3 * 4], p0[i + 3 * 4]);
        assert_eq!(p[3 + i * 4], p0[3 + i * 4]);
    }
}

#[test]
fn smoother_matches_b9bf_oracle_and_preserves_failure_output() {
    let xf = [1.0, -2.0];
    let qf = [4.0, 0.5, 0.5, 9.0];
    let xb = [1.5, -1.0];
    let qb = [2.0, -0.2, -0.2, 3.0];
    let mut xs = [0.0; 2];
    let mut qs = [0.0; 4];
    assert!(smoother(&xf, &qf, &xb, &qb, 2, &mut xs, &mut qs).is_ok());
    let ex = [1.357738840216938, -1.228201919065498];
    let eq = [
        1.325823946599916,
        -5.798915310805172e-2,
        -5.798915310805172e-2,
        2.237380058406341,
    ];
    for i in 0..2 {
        assert!((xs[i] - ex[i]).abs() < 1e-14, "xs{i}");
    }
    for i in 0..4 {
        assert!((qs[i] - eq[i]).abs() < 1e-14, "qs{i}");
    }
    let qbad = [1.0, 2.0, 2.0, 4.0];
    xs = [7.0; 2];
    qs = [8.0; 4];
    assert!(smoother(&xf, &qbad, &xb, &qb, 2, &mut xs, &mut qs).is_err());
    assert_eq!(xs, [7.0; 2]);
    assert_eq!(qs, [8.0; 4]);
}
