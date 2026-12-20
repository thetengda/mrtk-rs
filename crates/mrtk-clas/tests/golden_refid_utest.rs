//! golden reproduction of upstream tests/utest/utest_clas_refid.c encoding
//! vectors — NMEA reference-station id from channel PRN/facility state.

use mrtk_clas::health::clas_nmea_refid;

fn id(chs: &[(bool, i32, i32)], nch: usize) -> i32 {
    clas_nmea_refid(chs, nch)
}

#[test]
fn refid_upstream_vectors() {
    // 1ch PRN 194 facility 0 -> 0201
    assert_eq!(id(&[(true, 194, 0), (false, 0, -1)], 1), 201);
    // 2ch PRN 196/197 facility 1 -> 0452
    assert_eq!(id(&[(true, 196, 1), (true, 197, 1)], 2), 452);
    // merge off ignores ch2 -> 0402
    assert_eq!(id(&[(true, 196, 1), (true, 197, 1)], 1), 402);
    // 2ch facility mismatch -> 0459
    assert_eq!(id(&[(true, 196, 1), (true, 197, 3)], 2), 459);
    // ch2 without corrections -> 0402
    assert_eq!(id(&[(true, 196, 1), (false, 197, 1)], 2), 402);
    // only ch2 PRN 199 facility 2 -> 0073
    assert_eq!(id(&[(false, 196, 1), (true, 199, 2)], 2), 73);
    // no corrections -> 0000
    assert_eq!(id(&[(false, 0, -1), (false, 0, -1)], 2), 0);
}
