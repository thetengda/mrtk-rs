//! fidelity: upstream NVS frame machine and message dispatch using the five
//! upstream fuzz-corpus blocks. Positive x4a/x4b corpus witnesses are zero-
//! valued ion/UTC payloads; xf5/xf7 corpus witnesses exercise upstream length
//! negative paths.

use mrtk_rcv::nvs::input_nvs;
use mrtk_rcv::sbf::Raw;

fn run(bytes: &[u8]) -> Vec<i32> {
    let mut raw = Raw::default();
    let mut events = Vec::new();
    for &byte in bytes {
        let ret = input_nvs(&mut raw, byte);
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
fn nvs_upstream_fuzz_corpus_event_surface_matches_b9bf() {
    for name in ["4a", "4b", "e5", "f5", "f7"] {
        let bytes = std::fs::read(format!(
            "{}/tests/data/corpus/nvs/{}",
            env!("CARGO_MANIFEST_DIR"),
            name
        ))
        .unwrap();
        let oracle = oracle_rets(&format!(
            "{}/tests/data/nvs_{}_b9bf_oracle.txt",
            env!("CARGO_MANIFEST_DIR"),
            name
        ));
        assert_eq!(run(&bytes), oracle, "nvs corpus {name}");
    }
}
