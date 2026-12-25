//! Coordinate transforms: ECEF/geodetic/ENU.
//! fidelity: src/core/mrtk_coords.c (MRTKLIB develop @ b9bf8206)

use std::f64::consts::PI;

/// fidelity: mrtk_const.h:86-89
pub const RE_WGS84: f64 = 6378137.0;
pub const FE_WGS84: f64 = 1.0 / 298.257223563;

fn dot2(a: f64, b: f64) -> f64 {
    a * a + b * b
}

/// ECEF xyz (m) -> geodetic (lat, lon rad; h m). fidelity: ecef2pos
pub fn ecef2pos(r: &[f64; 3]) -> [f64; 3] {
    let e2 = FE_WGS84 * (2.0 - FE_WGS84);
    let r2 = dot2(r[0], r[1]);
    let mut z = r[2];
    let mut zk = 0.0;
    let mut v = RE_WGS84;
    while (z - zk).abs() >= 1e-4 {
        zk = z;
        let sinp = z / (r2 + z * z).sqrt();
        v = RE_WGS84 / (1.0 - e2 * sinp * sinp).sqrt();
        z = r[2] + v * e2 * sinp;
    }
    let lat = if r2 > 1e-12 {
        (z / r2.sqrt()).atan()
    } else if r[2] > 0.0 {
        PI / 2.0
    } else {
        -PI / 2.0
    };
    let lon = if r2 > 1e-12 { r[1].atan2(r[0]) } else { 0.0 };
    let h = (r2 + z * z).sqrt() - v;
    [lat, lon, h]
}

/// geodetic (lat, lon rad; h m) -> ECEF xyz (m). fidelity: pos2ecef
pub fn pos2ecef(pos: &[f64; 3]) -> [f64; 3] {
    let (sinp, cosp) = pos[0].sin_cos();
    let (sinl, cosl) = pos[1].sin_cos();
    let e2 = FE_WGS84 * (2.0 - FE_WGS84);
    let v = RE_WGS84 / (1.0 - e2 * sinp * sinp).sqrt();
    [
        (v + pos[2]) * cosp * cosl,
        (v + pos[2]) * cosp * sinl,
        (v * (1.0 - e2) + pos[2]) * sinp,
    ]
}

/// rotation matrix ECEF->ENU at pos, row-major rows (east, north, up).
/// Upstream stores E in column-major for matmul; rows here are the transpose of
/// that memory layout. fidelity: xyz2enu
pub fn xyz2enu(pos: &[f64; 3]) -> [f64; 9] {
    let (sinp, cosp) = pos[0].sin_cos();
    let (sinl, cosl) = pos[1].sin_cos();
    [
        -sinl,
        cosl,
        0.0,
        -sinp * cosl,
        -sinp * sinl,
        cosp,
        cosp * cosl,
        cosp * sinl,
        sinp,
    ]
}

/// rotate an ECEF covariance matrix to ENU at pos. Both matrices use
/// row-major order here; upstream covenu uses column-major BLAS storage but
/// computes the same Q = E*P*E^T.
pub fn covenu(pos: &[f64; 3], p: &[f64; 9]) -> [f64; 9] {
    let e = xyz2enu(pos);
    let mut ep = [0.0; 9];
    let mut q = [0.0; 9];
    for i in 0..3 {
        for j in 0..3 {
            for k in 0..3 {
                ep[i * 3 + j] += e[i * 3 + k] * p[k * 3 + j];
            }
        }
    }
    for i in 0..3 {
        for j in 0..3 {
            for k in 0..3 {
                q[i * 3 + j] += ep[i * 3 + k] * e[j * 3 + k];
            }
        }
    }
    q
}

/// rotate ECEF vector r to ENU at pos. fidelity: ecef2enu
pub fn ecef2enu(pos: &[f64; 3], r: &[f64; 3]) -> [f64; 3] {
    let e = xyz2enu(pos);
    [
        e[0] * r[0] + e[1] * r[1] + e[2] * r[2],
        e[3] * r[0] + e[4] * r[1] + e[5] * r[2],
        e[6] * r[0] + e[7] * r[1] + e[8] * r[2],
    ]
}

pub const CLIGHT: f64 = 299792458.0;
pub const OMGE: f64 = 7.2921151467e-5;

/// Ionospheric pierce point position and slant factor.
/// fidelity: src/models/mrtk_atmos.c ionppp. Kept in the dependency-free core
/// coordinate layer so file-format consumers can use it without a crate cycle.
pub fn ionppp(pos: &[f64; 3], azel: &[f64; 2], re: f64, hion: f64) -> (f64, [f64; 3]) {
    let rp = re / (re + hion) * azel[1].cos();
    let ap = PI / 2.0 - azel[1] - rp.asin();
    let sinap = ap.sin();
    let tanap = ap.tan();
    let cosaz = azel[0].cos();
    let lat = (pos[0].sin() * ap.cos() + pos[0].cos() * sinap * cosaz).asin();
    let lon = if (pos[0] > 70.0 * (PI / 180.0) && tanap * cosaz > (PI / 2.0 - pos[0]).tan())
        || (pos[0] < -70.0 * (PI / 180.0) && -tanap * cosaz > (PI / 2.0 + pos[0]).tan())
    {
        pos[1] + PI - (sinap * azel[0].sin() / lat.cos()).asin()
    } else {
        pos[1] + (sinap * azel[0].sin() / lat.cos()).asin()
    };
    (1.0 / (1.0 - rp * rp).sqrt(), [lat, lon, 0.0])
}

/// geometric distance with sagnac correction. fidelity: geodist
/// enu vector to ecef. fidelity: mrtk_coords.c enu2ecef — transpose rotation of xyz2enu
pub fn enu2ecef(pos: &[f64; 3], e: &[f64; 3]) -> [f64; 3] {
    let em = xyz2enu(pos);
    // column-major E: r[i] = sum_j E[i + j*3] * e[j] is the NN product; the transpose
    // product r = E^T e uses r[i] = sum_j E[j + i*3] * e[j]
    // upstream matmul("TN"): r[i] = sum_j E[j + i*3] e[j] — column i of the
    // column-major matrix dotted with e
    let mut r = [0.0; 3];
    for i in 0..3 {
        r[i] = em[i] * e[0] + em[i + 3] * e[1] + em[i + 6] * e[2];
    }
    r
}

fn norm3_upstream(v: &[f64; 3]) -> f64 {
    // fidelity: upstream norm() delegates to dot(), which accumulates backwards.
    (v[2] * v[2] + v[1] * v[1] + v[0] * v[0]).sqrt()
}

pub fn geodist(rs: &[f64; 3], rr: &[f64; 3]) -> (f64, [f64; 3]) {
    let rn = norm3_upstream(rs);
    if rn < RE_WGS84 {
        return (-1.0, [0.0; 3]);
    }
    let mut e = [rs[0] - rr[0], rs[1] - rr[1], rs[2] - rr[2]];
    let r = norm3_upstream(&e);
    for ei in e.iter_mut() {
        *ei /= r;
    }
    (r + OMGE * (rs[0] * rr[1] - rs[1] * rr[0]) / CLIGHT, e)
}

/// satellite azimuth/elevation. fidelity: satazel
pub fn satazel(pos: &[f64; 3], e: &[f64; 3]) -> (f64, [f64; 2]) {
    let mut azel = [0.0, std::f64::consts::PI / 2.0];
    if pos[2] > -RE_WGS84 {
        let enu = ecef2enu(pos, e);
        let d2 = enu[0] * enu[0] + enu[1] * enu[1];
        let az = if d2 < 1e-12 {
            0.0
        } else {
            enu[0].atan2(enu[1])
        };
        azel[0] = if az < 0.0 {
            az + 2.0 * std::f64::consts::PI
        } else {
            az
        };
        azel[1] = enu[2].asin();
    }
    (azel[1], azel)
}

/// DOP computation. fidelity: dops — returns (gdop, pdop, hdop, vdop)
pub fn dops(azel: &[[f64; 2]], elmin: f64) -> [f64; 4] {
    use crate::linalg::{matinv, Mat};
    let mut h: Vec<f64> = Vec::new(); // n x 4 rows, we build column-major n*4
    let mut n = 0usize;
    for a in azel.iter() {
        if a[1] < elmin || a[1] <= 0.0 {
            continue;
        }
        let (cosel, sinel) = (a[1].cos(), a[1].sin());
        h.push(cosel * a[0].sin());
        h.push(cosel * a[0].cos());
        h.push(sinel);
        h.push(1.0);
        n += 1;
    }
    if n < 4 {
        return [0.0; 4];
    }
    // Q = (H^T H)^-1 with H n x 4 row-major in h; compute in column-major manually
    let mut qm = Mat::zeros(4, 4);
    for i in 0..4 {
        for j in 0..4 {
            let mut s = 0.0;
            for k in 0..n {
                s += h[k * 4 + i] * h[k * 4 + j];
            }
            qm.set(i, j, s);
        }
    }
    if matinv(&mut qm).is_err() {
        return [0.0; 4];
    }
    let pdop_xy = qm.get(0, 0) + qm.get(1, 1);
    let pdop = (pdop_xy + qm.get(2, 2)).sqrt();
    let gdop = (pdop_xy + qm.get(2, 2) + qm.get(3, 3)).sqrt();
    let hdop = pdop_xy.sqrt();
    let vdop = qm.get(2, 2).sqrt();
    [gdop, pdop, hdop, vdop]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_ecef_roundtrip_tokyo() {
        let pos = [35.6812f64.to_radians(), 139.7671f64.to_radians(), 40.0];
        let r = pos2ecef(&pos);
        let back = ecef2pos(&r);
        assert!((back[0] - pos[0]).abs() < 1e-12);
        assert!((back[1] - pos[1]).abs() < 1e-12);
        assert!((back[2] - pos[2]).abs() < 1e-6);
    }

    #[test]
    fn geodist_norm_accumulates_upstream_reverse_order() {
        /* fidelity: upstream geodist uses norm(), whose dot accumulation is
        backwards. The input below makes forward accumulation differ by one
        distance ulp (about 3.7 nanometres at satellite range). */
        let rs = [
            -1.90130593061551377e7,
            1.80665543207360953e7,
            1.37162801867839321e7,
        ];
        let rr = [
            -1.95944779408462648e6,
            -3.65193032644721679e4,
            -4.04071481690094806e5,
        ];
        let (r, e) = geodist(&rs, &rr);
        assert_eq!(r, 2.85995065284299143e7);
        assert_eq!(
            e,
            [
                -5.96290594396996165e-1,
                6.32985718246684592e-1,
                4.93727260265630741e-1,
            ]
        );
    }

    #[test]
    fn enu_rotation_known_value() {
        // at lat=0, lon=0: east=(0,1,0), north=(0,0,1), up=(1,0,0)
        let e = xyz2enu(&[0.0, 0.0, 0.0]);
        assert_eq!(e, [0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0]);
        // rotate unit x at lon=90E lat=0: east should be -1? east direction at lon 90: (-sin90, cos90,0)=(-1,0,0)
        let r = ecef2enu(&[0.0, std::f64::consts::FRAC_PI_2, 0.0], &[1.0, 0.0, 0.0]);
        assert!((r[0] - -1.0).abs() < 1e-12, "east {:?}", r);
        assert!(r[1].abs() < 1e-12);
        assert!(r[2].abs() < 1e-12);
    }

    #[test]
    fn poles_and_zero_do_not_nan() {
        for pos in [
            [std::f64::consts::FRAC_PI_2, 0.0, 100.0],
            [0.0, 0.0, -6378137.0],
        ] {
            let r = pos2ecef(&pos);
            let back = ecef2pos(&r);
            assert!(back.iter().all(|x| x.is_finite()));
        }
    }
}

/// rotate a local ENU covariance matrix (3x3, row-major flattened) into ECEF —
/// fidelity: rtkcmn.c covecef. E is the ecef2enu rotation; Q_ecef = Eᵀ·Q_enu·E
pub fn covecef(pos: &[f64; 3], q: &[f64; 9]) -> [f64; 9] {
    let (sl, cl) = pos[1].sin_cos();
    let (sb, cb) = pos[0].sin_cos();
    // ecef2enu rotation rows
    let e = [
        [-sl, cl, 0.0],
        [-sb * cl, -sb * sl, cb],
        [cb * cl, cb * sl, sb],
    ];
    // qv = Eᵀ Q E
    let mut qe = [0.0f64; 9];
    for i in 0..3 {
        for j in 0..3 {
            let mut acc = 0.0;
            for k in 0..3 {
                for l in 0..3 {
                    acc += e[k][i] * q[k + l * 3] * e[l][j];
                }
            }
            qe[i + j * 3] = acc;
        }
    }
    qe
}
