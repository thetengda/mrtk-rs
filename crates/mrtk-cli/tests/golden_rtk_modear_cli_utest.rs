//! upstream oracle: pos2-armode=instantaneous RTK postprocessing.
//! Oracle generated with MRTKLIB b9bf `mrtk post -k
//! tests/reference/rtk_instantaneous_reference.conf` over the bundled RINEX2
//! rover/base/nav fixture. Q/ns must match every epoch; the numeric lane is
//! already near byte-equal, with three documented display-residual rows.

use std::path::Path;
use std::process::Command;

#[test]
fn post_cli_rtk_instantaneous_matches_upstream_oracle() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("mrtk_cli_rtk_inst_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.pos");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .arg("post")
        .arg("-k")
        .arg(root.join("tests/reference/rtk_instantaneous_reference.conf"))
        .arg("-o")
        .arg(&out)
        .arg(root.join("tests/data/rinex3/07590920.05o"))
        .arg(root.join("tests/data/rinex3/30400920.05o"))
        .arg(root.join("tests/data/rinex3/07590920.05n"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let expected_text =
        std::fs::read_to_string(root.join("tests/reference/rtk_instantaneous_reference_c.pos"))
            .unwrap();
    let got_text = std::fs::read_to_string(&out).unwrap();
    let expected: Vec<&str> = expected_text
        .lines()
        .filter(|l| l.starts_with("2005/"))
        .collect();
    let got: Vec<&str> = got_text
        .lines()
        .filter(|l| l.starts_with("2005/"))
        .collect();
    assert_eq!(got.len(), 120);
    assert_eq!(expected.len(), got.len());

    let mut exact = 0usize;
    let mut q_ns_mismatch = 0usize;
    let mut first_q2 = None;
    let mut expected_first_q2 = None;
    for (e, g) in expected.iter().zip(got.iter()) {
        if e == g {
            exact += 1;
        }
        let ep: Vec<&str> = e.split_whitespace().collect();
        let gp: Vec<&str> = g.split_whitespace().collect();
        if ep[5] != gp[5] || ep[6] != gp[6] {
            q_ns_mismatch += 1;
        }
        if gp[5] == "2" && first_q2.is_none() {
            first_q2 = Some(gp[1].to_string());
        }
        if ep[5] == "2" && expected_first_q2.is_none() {
            expected_first_q2 = Some(ep[1].to_string());
        }
    }
    assert_eq!(q_ns_mismatch, 0, "Q/ns sequence diverged from upstream");
    assert_eq!(first_q2.as_deref(), Some("00:43:30.000"));
    assert_eq!(first_q2, expected_first_q2);
    assert!(
        exact >= 117,
        "instantaneous oracle byte-equality regressed: {exact}/120 exact rows"
    );
}
