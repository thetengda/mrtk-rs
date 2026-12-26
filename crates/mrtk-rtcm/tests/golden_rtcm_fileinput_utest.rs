//! upstream-shaped RTCM2/RTCM3 file-input wrappers: byte pump, first nonzero
//! event, 4096-byte batch return, and EOF=-2 semantics.

use mrtk_rtcm::rtcm::{input_rtcm3f, Rtcm};
use mrtk_rtcm::rtcm2::input_rtcm2f;
use std::io::Cursor;

fn hexbytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn rtcm3_file_input_returns_first_event_and_eof() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/rtcm1041_irn_oracle.txt"
    ))
    .unwrap();
    let hex = text.trim().split('|').nth(1).unwrap();
    let frame = hexbytes(hex);
    let mut rtcm = Rtcm::default();
    let mut cur = Cursor::new(frame);
    assert_eq!(input_rtcm3f(&mut rtcm, &mut cur), 2);
    assert_eq!(input_rtcm3f(&mut rtcm, &mut cur), -2);
}

#[test]
fn rtcm3_file_input_returns_zero_every_4096_bytes() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/rtcm1041_irn_oracle.txt"
    ))
    .unwrap();
    let hex = text.trim().split('|').nth(1).unwrap();
    let frame = hexbytes(hex);
    let mut bytes = vec![0u8; 4095];
    bytes.extend_from_slice(&frame);
    let mut rtcm = Rtcm::default();
    let mut cur = Cursor::new(bytes);
    assert_eq!(input_rtcm3f(&mut rtcm, &mut cur), 0);
    assert_eq!(input_rtcm3f(&mut rtcm, &mut cur), 2);
}

#[test]
fn rtcm2_file_input_batch_and_eof_semantics() {
    let mut rtcm = Rtcm::default();
    let mut cur = Cursor::new(vec![0u8; 4096]);
    assert_eq!(input_rtcm2f(&mut rtcm, &mut cur), 0);
    assert_eq!(input_rtcm2f(&mut rtcm, &mut cur), -2);
}
