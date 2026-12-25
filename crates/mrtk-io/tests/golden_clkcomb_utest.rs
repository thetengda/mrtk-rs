//! fidelity: mrtk_rinex.c readrnxc/combpclk — wildcard precise-clock files are
//! read in expath order and nonzero same-time satellite clocks from later files replace earlier ones.
use mrtk_io::clk::read_clk_pattern;

#[test]
fn clk_wildcard_combines_like_b9bf() {
    let dir = std::env::temp_dir().join(format!("mrtk_clkcomb_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/igs15904.clk");
    let text = std::fs::read_to_string(&src).unwrap();
    std::fs::write(dir.join("a.clk"), &text).unwrap();
    std::fs::write(
        dir.join("b.clk"),
        text.replacen("  1.152495175312e-04", "  1.152495175313e-04", 1),
    )
    .unwrap();
    let rows = read_clk_pattern(&format!("{}/*.clk", dir.display()));
    assert_eq!(rows.len(), 360);
    let first = rows.iter().find(|r| r.sat == 4).unwrap();
    assert_eq!(
        first.clock, 1.152495175313e-4,
        "later b.clk row must override"
    );
    assert!((first.std - 2.244833312292638e-11).abs() < 1e-16);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn clk_mixed_wildcard_aborts_before_combine_like_b9bf() {
    // upstream oracle: a.clk + duplicate b.clk + non-clock c.obs makes
    // readrnxc return 0 before combpclk; nav still holds the raw 24 epoch rows
    // (720 satellite rows in Rust's flattened representation).
    let dir = std::env::temp_dir().join(format!("mrtk_clkmixed_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    std::fs::copy(root.join("igs15904.clk"), dir.join("a.clk")).unwrap();
    std::fs::copy(root.join("igs15904.clk"), dir.join("b.clk")).unwrap();
    std::fs::copy(root.join("07590920.05o"), dir.join("c.obs")).unwrap();
    let rows = read_clk_pattern(&format!("{}/*", dir.display()));
    assert_eq!(rows.len(), 720);
    let _ = std::fs::remove_dir_all(dir);
}
