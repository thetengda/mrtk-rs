//! fidelity: tests/utest/t_preceph.c — sp3/clk parse parity (epoch counts over upstream data).
use mrtk_io::clk::read_clk;
use mrtk_io::sp3::read_sp3;
use std::path::Path;

#[test]
fn utest1_sp3_epoch_count() {
    // upstream: readsp3(igs15904.sp3) fills nav.ne == 96 epochs
    let peph = read_sp3(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.sp3")
            .as_path(),
    )
    .unwrap();
    let mut epochs = std::collections::BTreeSet::new();
    for p in &peph {
        epochs.insert((p.time.sec, (p.time.frac * 1e9) as i64));
    }
    assert_eq!(epochs.len(), 96, "sp3 epoch count");
}

#[test]
fn utest3_clk_parse() {
    // upstream utest3: readrnxc on igs15904.cls/clk — clk parses with entries
    let pclk = read_clk(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/igs15904.clk")
            .as_path(),
    )
    .unwrap();
    assert!(!pclk.is_empty(), "clk entries");
    // upstream asserts nav.nc > 0 after reading; sanity: multiple epochs present
    let mut epochs = std::collections::BTreeSet::new();
    for c in &pclk {
        epochs.insert((c.time.sec, (c.time.frac * 1e9) as i64));
    }
    assert!(epochs.len() > 1, "clk epochs {}", epochs.len());
}
