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

fn setbits(buff: &mut [u8], pos: usize, len: usize, data: i32) {
    let mask = if len == 32 {
        u64::MAX
    } else {
        (1u64 << len) - 1
    };
    mrtk_rtcm::frame::setbitu(buff, pos, len, (data as i64 as u64) & mask);
}

fn set_u(buff: &mut [u8], pos: &mut usize, len: usize, data: u64) {
    mrtk_rtcm::frame::setbitu(buff, *pos, len, data);
    *pos += len;
}

fn set_s(buff: &mut [u8], pos: &mut usize, len: usize, data: i32) {
    setbits(buff, *pos, len, data);
    *pos += len;
}

fn rtcm2_type17_fixture() -> Rtcm {
    let mut rtcm = Rtcm::default();
    rtcm.time = mrtk_core::time::Gtime::gpst(2400, 345600.0);
    mrtk_rtcm::frame::setbitu(&mut rtcm.buff, 8, 6, 17);
    mrtk_rtcm::frame::setbitu(&mut rtcm.buff, 14, 10, 123);
    mrtk_rtcm::frame::setbitu(&mut rtcm.buff, 24, 13, 1000);
    mrtk_rtcm::frame::setbitu(&mut rtcm.buff, 37, 3, 1);
    let mut i = 48usize;
    set_u(&mut rtcm.buff, &mut i, 10, 352);
    set_s(&mut rtcm.buff, &mut i, 14, -1234);
    set_u(&mut rtcm.buff, &mut i, 8, 77);
    set_u(&mut rtcm.buff, &mut i, 16, 1234);
    set_s(&mut rtcm.buff, &mut i, 16, -1111);
    set_s(&mut rtcm.buff, &mut i, 8, 22);
    set_s(&mut rtcm.buff, &mut i, 16, -333);
    set_s(&mut rtcm.buff, &mut i, 16, 444);
    set_s(&mut rtcm.buff, &mut i, 16, -555);
    set_u(&mut rtcm.buff, &mut i, 32, 123456789);
    set_s(&mut rtcm.buff, &mut i, 16, -666);
    set_u(&mut rtcm.buff, &mut i, 32, 5153);
    set_u(&mut rtcm.buff, &mut i, 16, 2345);
    set_s(&mut rtcm.buff, &mut i, 32, -98765432);
    set_s(&mut rtcm.buff, &mut i, 16, 777);
    set_s(&mut rtcm.buff, &mut i, 32, 87654321);
    set_s(&mut rtcm.buff, &mut i, 16, -888);
    set_s(&mut rtcm.buff, &mut i, 32, 45678901);
    set_s(&mut rtcm.buff, &mut i, 16, 999);
    set_s(&mut rtcm.buff, &mut i, 24, -12345);
    set_s(&mut rtcm.buff, &mut i, 32, -12345678);
    set_u(&mut rtcm.buff, &mut i, 10, 555);
    set_s(&mut rtcm.buff, &mut i, 22, -123456);
    set_u(&mut rtcm.buff, &mut i, 5, 7);
    i += 3;
    set_s(&mut rtcm.buff, &mut i, 8, -12);
    set_u(&mut rtcm.buff, &mut i, 2, 1);
    set_u(&mut rtcm.buff, &mut i, 4, 9);
    set_u(&mut rtcm.buff, &mut i, 6, 13);
    set_u(&mut rtcm.buff, &mut i, 1, 1);
    assert_eq!(i - 48, 477, "upstream type17 payload fixture width");
    rtcm.len = 66;
    rtcm
}

#[test]
fn rtcm2_type17_ephemeris_matches_upstream_oracle() {
    let mut rtcm = rtcm2_type17_fixture();
    let ret = mrtk_rtcm::rtcm2::decode_rtcm2(&mut rtcm);
    assert_eq!(ret, 2);
    assert_eq!(rtcm.ephsat, 7);
    assert_eq!(rtcm.ephset, 0);
    let eph = rtcm.nav_eph[6];
    assert_eq!(eph.sat, 7);
    assert_eq!(
        eph.week, 2400,
        "week oracle is valid for the b9bf-era test clock"
    );
    assert_eq!(
        (eph.iode, eph.iodc, eph.code, eph.flag, eph.sva, eph.svh),
        (77, 555, 1, 1, 9, 13)
    );
    assert_eq!(eph.toes, 2345.0, "upstream type17 leaves toes unscaled");
    assert!((eph.idot - -4.4073264399796843e-10).abs() < 1e-24);
    assert!((eph.f0 - -5.7488679885864258e-05).abs() < 1e-20);
    assert!((eph.f1 - -1.2630607670871538e-10).abs() < 1e-24);
    assert!((eph.f2 - 6.10622663543836e-16).abs() < 1e-30);
    assert_eq!(eph.crs, -10.40625);
    assert!((eph.deln - 1.5857803398306156e-10).abs() < 1e-24);
    assert!((eph.cuc - -1.0337680578231812e-06).abs() < 1e-20);
    assert!((eph.e - 0.014372261823154984).abs() < 1e-18);
    assert_eq!(eph.cus, -666.0, "upstream type17 leaves cus unscaled");
    assert!((eph.a - 9.6600739198038355e-05).abs() < 1e-20);
    assert!((eph.omg0 - -0.1444857360794316).abs() < 1e-15);
    assert!((eph.cic - 1.4472752809524536e-06).abs() < 1e-20);
    assert!((eph.i0 - 0.12823109091678733).abs() < 1e-15);
    assert!((eph.cis - -1.6540288925170898e-06).abs() < 1e-20);
    assert!((eph.omg - 0.066824490113954887).abs() < 1e-15);
    assert_eq!(eph.crc, 31.21875);
    assert!((eph.omgd - -4.4091122286506646e-09).abs() < 1e-23);
    assert!((eph.m0 - -0.018060715547010869).abs() < 1e-15);
    assert!((eph.tgd[0] - -5.5879354476928711e-09).abs() < 1e-23);
}
