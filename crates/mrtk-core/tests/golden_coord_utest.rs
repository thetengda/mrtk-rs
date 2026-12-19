//! fidelity: tests/utest/t_coord.c — upstream coordinate transform test vectors, exact parity.
use mrtk_core::coord::{ecef2enu, ecef2pos, enu2ecef, pos2ecef};
use std::f64::consts::PI;

const R2D: f64 = 180.0 / PI;
const D2R: f64 = PI / 180.0;

#[test]
fn utest1_ecef2pos() {
    let pos = ecef2pos(&[0.0, 0.0, 0.0]);
    assert!(pos[2] < 0.0);
    let pos = ecef2pos(&[10000000.0, 0.0, 0.0]);
    assert!(pos[0] == 0.0 && pos[1] == 0.0 && pos[2] > 0.0);
    let pos = ecef2pos(&[0.0, 10000000.0, 0.0]);
    assert!(pos[0] == 0.0 && (pos[1] - PI / 2.0).abs() < 1e-6 && pos[2] > 0.0);
    let pos = ecef2pos(&[0.0, 0.0, 10000000.0]);
    assert!((pos[0] - PI / 2.0).abs() < 1e-6 && pos[2] > 0.0);
    let pos = ecef2pos(&[0.0, 0.0, -10000000.0]);
    assert!((pos[0] + PI / 2.0).abs() < 1e-6 && pos[2] > 0.0);
    let pos = ecef2pos(&[-3.5173197701e6, 4.1316679161e6, 3.3412651227e6]);
    assert!(
        (pos[0] * R2D - 3.1796021375e1).abs() < 1e-7
            && (pos[1] * R2D - 1.3040799917e2).abs() < 1e-7
            && (pos[2] - 6.8863206206e1).abs() < 1e-4
    );
    let pos = ecef2pos(&[-3.5173197701e6, 4.1316679161e6, -3.3412651227e6]);
    assert!(
        (pos[0] * R2D + 3.1796021375e1).abs() < 1e-7
            && (pos[1] * R2D - 1.3040799917e2).abs() < 1e-7
            && (pos[2] - 6.8863206206e1).abs() < 1e-4
    );
}

#[test]
fn utest2_roundtrip() {
    let mut lat = -90.0;
    while lat <= 90.0 {
        let mut lon = -180.0;
        while lon < 180.0 {
            let mut h = -10.0;
            while h < 10000.0 {
                let pos = [lat * D2R, lon * D2R, h];
                let r = pos2ecef(&pos);
                let posi = ecef2pos(&r);
                assert!(
                    (lat - posi[0] * R2D).abs() < 1e-7
                        && (lat == -90.0 || lat == 90.0 || (lon - posi[1] * R2D).abs() < 1e-7)
                        && (h - posi[2]).abs() < 1e-4
                );
                h += 100.0;
            }
            lon += 5.0;
        }
        lat += 5.0;
    }
}

#[test]
fn utest3_enu() {
    let pos1 = [0.0, 0.0, 0.0];
    let pos2 = [35.0 * D2R, 140.0 * D2R, 0.0];
    let e = ecef2enu(&pos1, &[1.0, 0.0, 0.0]);
    assert!(e[0] == 0.0 && e[1] == 0.0 && e[2] == 1.0);
    let e = ecef2enu(&pos1, &[0.0, 1.0, 0.0]);
    assert!(e[0] == 1.0 && e[1] == 0.0 && e[2] == 0.0);
    let e = ecef2enu(&pos1, &[0.0, 0.0, 1.0]);
    assert!(e[0] == 0.0 && e[1] == 1.0 && e[2] == 0.0);
    let e = ecef2enu(&pos2, &[0.3, 0.4, 0.5]);
    assert!(
        (e[0] + 0.499254).abs() < 1e-6
            && (e[1] - 0.393916).abs() < 1e-6
            && (e[2] - 0.309152).abs() < 1e-6
    );
    let r = enu2ecef(&pos2, &e);
    assert!((r[0] - 0.3).abs() < 1e-6 && (r[1] - 0.4).abs() < 1e-6 && (r[2] - 0.5).abs() < 1e-6);
}
