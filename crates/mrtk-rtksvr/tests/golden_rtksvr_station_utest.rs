//! fidelity: rtksvr update_antpos — POSOPT_RTCM base-station position updates
//! from RTCM/raw station messages, including type1006 antenna-height handling.

fn oracle_type1006() -> Vec<u8> {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-rcv/tests/data/rtcm_sta_oracle.txt"),
    )
    .unwrap();
    let line = text.lines().find(|line| line.starts_with("1006|")).unwrap();
    let hex = line.split('|').nth(1).unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn expected_type1006_marker() -> [f64; 3] {
    let arp = [-3957021.1234, 3310222.9876, 4882422.5432];
    let pos = mrtk_core::coord::ecef2pos(&arp);
    let dr = mrtk_core::coord::enu2ecef(&pos, &[0.0, 0.0, -1.2345]);
    [arp[0] + dr[0], arp[1] + dr[1], arp[2] + dr[2]]
}

fn run_station(format: i32) -> mrtk_rtksvr::svr::RtkSvr {
    let bytes = oracle_type1006();
    let mut svr = mrtk_rtksvr::svr::RtkSvr::new();
    svr.format = [0, format, 0];
    svr.prcopt.refpos = 4; /* POSOPT_RTCM */
    svr.buff[1] = vec![0u8; bytes.len().max(8192)];
    svr.buff[1][..bytes.len()].copy_from_slice(&bytes);
    svr.nb[1] = bytes.len() as i32;
    svr.decoderaw(1);
    *svr
}

#[test]
fn rtksvr_update_antpos_from_rtcm3_type1006() {
    let svr = run_station(mrtk_rcv::STRFMT_RTCM3);
    let expected = expected_type1006_marker();
    for i in 0..3 {
        assert!(
            (svr.rtk.rb[i] - expected[i]).abs() < 1e-7,
            "rb[{i}] {} vs {}",
            svr.rtk.rb[i],
            expected[i]
        );
    }
    assert_eq!(svr.nmsg[1][4], 1);
}

#[test]
fn rtksvr_update_antpos_from_qgc_embedded_rtcm3_type1006() {
    let svr = run_station(mrtk_rcv::STRFMT_QGC);
    let expected = expected_type1006_marker();
    for i in 0..3 {
        assert!(
            (svr.rtk.rb[i] - expected[i]).abs() < 1e-7,
            "rb[{i}] {} vs {}",
            svr.rtk.rb[i],
            expected[i]
        );
    }
    assert_eq!(svr.nmsg[1][4], 1);
}
