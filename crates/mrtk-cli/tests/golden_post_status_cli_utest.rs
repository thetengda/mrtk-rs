//! upstream CLI surface: rnx2rtkp `-y level` enables `<outfile>.stat`.
//! Uses the small broadcast-only PPP fixture so the regression stays in the
//! default test set; numerical PPP state oracles live in mrtk-post.

use std::path::Path;
use std::process::Command;

#[test]
fn post_cli_y_writes_solution_status_file() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/rinex3");
    let tag = format!("mrtk_cli_stat_{}", std::process::id());
    let dir = std::env::temp_dir().join(tag);
    std::fs::create_dir_all(&dir).unwrap();
    let conf = dir.join("ppp_brdc.conf");
    std::fs::write(
        &conf,
        "pos1-posmode=ppp-kine\npos1-frequency=l1+2\npos1-elmask=15\npos1-ionoopt=est-stec\npos1-tropopt=est-ztd\npos1-navsys=1\npos1-sateph=brdc\npos1-correction=none\n",
    )
    .unwrap();
    let out = dir.join("out.pos");
    let stat_path = dir.join("out.pos.stat");
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(&stat_path);
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .arg("post")
        .arg("-k")
        .arg(&conf)
        .arg("-y")
        .arg("1")
        .arg("-o")
        .arg(&out)
        .arg(root.join("07590920.05o"))
        .arg(root.join("07590920.05n"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    let stat = std::fs::read_to_string(&stat_path)
        .unwrap_or_else(|e| panic!("missing stat file {}: {e}", stat_path.display()));
    let clk = stat.lines().filter(|l| l.starts_with("$CLK,")).count();
    let pos = stat.lines().filter(|l| l.starts_with("$POS,")).count();
    assert_eq!(clk, 120, "one clock record per broadcast PPP epoch");
    assert_eq!(
        pos, 120,
        "one position-state record per broadcast PPP epoch"
    );
    let ion = stat.lines().find(|l| l.starts_with("$ION,")).unwrap();
    let f: Vec<&str> = ion.split(',').collect();
    assert!(
        f[5].parse::<f64>().unwrap().abs() > 0.1 && f[6].parse::<f64>().unwrap().abs() > 0.1,
        "$ION must carry the SPP geometry azimuth/elevation: {ion}"
    );
}
