//! fidelity: rtksvr update_ssr — RTCM SSR corrections transfer through the
//! broadcast-IODE consistency gate into nav.ssr_ch[0].

use mrtk_core::time::Gtime;

fn oracle_ssr4_gps() -> Vec<u8> {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-rtcm/tests/data/rtcm_ssr456_oracle.txt"),
    )
    .unwrap();
    let line = text.lines().find(|line| line.starts_with("1060|")).unwrap();
    let hex = line.split('|').nth(1).unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn rtksvr_consumes_rtcm_ssr4_after_iode_gate() {
    let bytes = oracle_ssr4_gps();
    let mut svr = mrtk_rtksvr::svr::RtkSvr::new();
    svr.format = [mrtk_rcv::STRFMT_RTCM3, 0, 0];
    svr.rtcm[0].time = Gtime::gpst(2400, 345600.0);
    svr.nav_eph[4].iode = 5; /* upstream oracle SSR GPS PRN5 uses IODE5 */
    svr.buff[0] = vec![0u8; bytes.len().max(8192)];
    svr.buff[0][..bytes.len()].copy_from_slice(&bytes);
    svr.nb[0] = bytes.len() as i32;
    svr.decoderaw(0);

    let ssr = &svr.nav_ssr_ch[4];
    assert!(
        (ssr.deph[0] - 0.1234).abs() < 1e-12,
        "deph0 {}",
        ssr.deph[0]
    );
    assert!((ssr.deph[1] - 0.2).abs() < 1e-12, "deph1 {}", ssr.deph[1]);
    assert!(
        (ssr.dclk[0] - 0.1234).abs() < 1e-12,
        "dclk0 {}",
        ssr.dclk[0]
    );
    assert_eq!(ssr.iod[0], 3);
    assert_eq!(ssr.iod[1], 3);
    assert_eq!(ssr.iode, 5);
    assert_eq!(ssr.vendor, 1);
    assert_eq!(svr.rtcm[0].ssr[4].update, 0, "input update flag consumed");
    assert_eq!(svr.nmsg[0][7], 1);
}

#[test]
fn rtksvr_rtcm_ssr_iode_mismatch_is_not_copied_but_consumes_update() {
    let bytes = oracle_ssr4_gps();
    let mut svr = mrtk_rtksvr::svr::RtkSvr::new();
    svr.format = [mrtk_rcv::STRFMT_RTCM3, 0, 0];
    svr.rtcm[0].time = Gtime::gpst(2400, 345600.0);
    svr.nav_eph[4].iode = 6;
    svr.buff[0] = vec![0u8; bytes.len().max(8192)];
    svr.buff[0][..bytes.len()].copy_from_slice(&bytes);
    svr.nb[0] = bytes.len() as i32;
    svr.decoderaw(0);

    assert_eq!(svr.nav_ssr_ch[4].deph, [0.0; 3]);
    assert_eq!(svr.rtcm[0].ssr[4].update, 0, "input update flag consumed");
    assert_eq!(svr.nmsg[0][7], 1);
}

#[test]
fn rtksvr_rtcm_ssr_transfer_preserves_full_upstream_fields() {
    let mut svr = mrtk_rtksvr::svr::RtkSvr::new();
    let input = &mut svr.rtcm[0].ssr[4];
    input.update = 1;
    input.iod[0] = 3;
    input.iod[1] = 3;
    input.iode = 5;
    input.iodcrc = 7;
    input.refd = 1;
    input.stdpb[0] = 0.0012;
    input.yaw_ang = 90.0;
    input.yaw_rate = 0.439453125;
    svr.nav_eph[4].iode = 5;
    svr.update_ssr(0);

    let ssr = &svr.nav_ssr_ch[4];
    assert_eq!(ssr.iodcrc, 7);
    assert_eq!(ssr.refd, 1);
    assert!((ssr.stdpb[0] - 0.0012).abs() < 1e-9);
    assert_eq!(ssr.yaw_ang, 90.0);
    assert_eq!(ssr.yaw_rate, 0.439453125);
}
