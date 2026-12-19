//! fidelity: tests/utest/t_matrix.c — upstream matrix/lsq test vectors, exact numeric parity.
//! utest1/2/6 are C memory-management trivia, not applicable to Rust.
use mrtk_core::linalg::{matinv, matmul, Mat};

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
