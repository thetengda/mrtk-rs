//! fidelity: utest_qzs_health.c — QZSS LNAV L1 health bit semantics (#512)

use mrtk_nav::exclude::{satexclude, SYS_ALL};

fn check(sat: i32, svh: i32, expect: bool) {
    assert_eq!(
        satexclude(sat, svh, 0, SYS_ALL),
        expect,
        "sat={sat} svh=0x{svh:02X}"
    );
}

#[test]
fn golden_qzs_health() {
    let qzs = 96 + (196 - 193); // satno(SYS_QZS, 196) — upstream prn-97 band layout (NSATGLO=27)
    let gps = 5;
    check(qzs, 0x00, false);
    check(qzs, 0x01, false); // QZS-2/3/4: L1C/B not broadcast
    check(qzs, 0x10, false); // QZS-1R/6: L1C/A not broadcast
    check(qzs, 0x11, true); // broadcast L1 side unhealthy too
    check(qzs, 0x21, true); // L1 health
    check(qzs, 0x30, true);
    check(qzs, 0x18, true); // L2C
    check(qzs, 0x14, true); // L5
    check(qzs, 0x12, true); // L1C
    check(qzs, 0x08, true);
    check(qzs, 0x04, true);
    check(qzs, 0x02, true);
    check(qzs, -1, true);

    check(gps, 0x00, false);
    check(gps, 0x01, true);
    check(gps, 0x10, true);

    // exsats 2 (force-include) bypasses the health check
    assert!(
        !satexclude(qzs, 0x11, 2, SYS_ALL),
        "exsats=2 bypasses svh=0x11"
    );
}
