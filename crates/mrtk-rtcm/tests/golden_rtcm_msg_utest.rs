//! upstream-oracle RTCM special-message storage and message counters.

use mrtk_rtcm::rtcm::{input_rtcm3, Rtcm};

fn hexbytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn feed(hex: &str) -> (Rtcm, i32) {
    let mut rtcm = Rtcm::default();
    let mut ret = 0;
    for b in hexbytes(hex) {
        let r = input_rtcm3(&mut rtcm, b);
        if r != 0 {
            ret = r;
        }
    }
    (rtcm, ret)
}

#[test]
fn rtcm1029_unicode_text_matches_upstream_oracle() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/rtcm1029_msg_oracle.txt"
    ))
    .unwrap();
    let cols: Vec<&str> = text.trim().split('|').collect();
    let (rtcm, ret) = feed(cols[0]);
    assert_eq!(ret, 0, "upstream type1029 is a no-event special message");
    let nul = rtcm.msg.iter().position(|b| *b == 0).unwrap();
    assert_eq!(&rtcm.msg[..nul], b"Hi UTC");
    assert_eq!(rtcm.nmsg3[29], 1, "type1029 counter slot");
}

#[test]
fn rtcm3_message_counter_slots_match_upstream_mapping() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/rtcm_ssr12_oracle.txt"
    ))
    .unwrap();
    let line = text.lines().next().unwrap();
    let hex = line.split('|').nth(1).unwrap();
    let (rtcm, ret) = feed(hex);
    assert_eq!(ret, 10);
    assert_eq!(rtcm.nmsg3[57], 1, "type1057 counter slot");

    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/rtcm_ssr4076_12_oracle.txt"
    ))
    .unwrap();
    let line = text.lines().next().unwrap();
    let hex = line.split('|').nth(1).unwrap();
    let (rtcm, ret) = feed(hex);
    assert_eq!(ret, 10);
    assert_eq!(rtcm.nmsg3[306], 1, "type4076 proprietary counter slot");
}

#[test]
fn rtcm2_message_counter_matches_upstream_oracle() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/rtcm2_counter_oracle.txt"
    ))
    .unwrap();
    let cols: Vec<&str> = text.trim().split('|').collect();
    let bytes = hexbytes(cols[0]);
    let mut rtcm = Rtcm::default();
    rtcm.time = mrtk_core::time::Gtime::gpst(2400, 345600.0);
    rtcm.buff[..bytes.len()].copy_from_slice(&bytes);
    let ret = mrtk_rtcm::rtcm2::decode_rtcm2(&mut rtcm);
    assert_eq!(ret, 0);
    assert_eq!(rtcm.nmsg2[36], 1);
    assert_eq!(rtcm.nmsg2[0], 0);
}
