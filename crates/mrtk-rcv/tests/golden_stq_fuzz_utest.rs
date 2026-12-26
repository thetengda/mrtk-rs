//! fidelity: upstream SkyTraq frame machine checksum negative paths using the
//! twelve upstream fuzz-corpus blocks. All seeds carry valid framing/length
//! but zero payload bytes, so upstream uniformly rejects checksum at byte107.

use mrtk_rcv::sbf::Raw;
use mrtk_rcv::stq::input_stq;

fn run(bytes: &[u8]) -> Vec<i32> {
    let mut raw = Raw::default();
    let mut events = Vec::new();
    for &byte in bytes {
        let ret = input_stq(&mut raw, byte);
        if ret != 0 {
            events.push(ret);
        }
    }
    events
}

fn oracle_rets(path: &str) -> Vec<i32> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|line| {
            line.split_whitespace()
                .find_map(|tok| tok.strip_prefix("ret="))
                .and_then(|v| v.parse::<i32>().ok())
        })
        .collect()
}

#[test]
fn stq_upstream_fuzz_corpus_event_surface_matches_b9bf() {
    for name in [
        "5c", "83", "84", "dc", "dd", "de", "df", "e0", "e1", "e2", "e3", "e5",
    ] {
        let bytes = std::fs::read(format!(
            "{}/tests/data/corpus/stq/{}",
            env!("CARGO_MANIFEST_DIR"),
            name
        ))
        .unwrap();
        let oracle = oracle_rets(&format!(
            "{}/tests/data/stq_{}_b9bf_oracle.txt",
            env!("CARGO_MANIFEST_DIR"),
            name
        ));
        assert_eq!(run(&bytes), oracle, "stq corpus {name}");
    }
}

#[test]
fn input_rawf_stq_honors_upstream_sync_scan_limit_and_frame_read() {
    /* upstream input_stqf returns 0 after the 4097th non-sync byte, then reads
    one complete framed message on the next call. This corpus frame is known
    checksum-invalid and must surface as -1 rather than being byte-pumped past
    the scan-limit control-flow difference. */
    let valid = std::fs::read(format!(
        "{}/tests/data/corpus/stq/e0",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut bytes = vec![0u8; 4097];
    bytes.extend_from_slice(&valid);
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_STQ, &mut cur),
        0
    );
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_STQ, &mut cur),
        -1
    );
}
