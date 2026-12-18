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

/// rotate ECEF vector r to ENU at pos. fidelity: ecef2enu
pub fn ecef2enu(pos: &[f64; 3], r: &[f64; 3]) -> [f64; 3] {
    let e = xyz2enu(pos);
    [
        e[0] * r[0] + e[1] * r[1] + e[2] * r[2],
        e[3] * r[0] + e[4] * r[1] + e[5] * r[2],
        e[6] * r[0] + e[7] * r[1] + e[8] * r[2],
    ]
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
