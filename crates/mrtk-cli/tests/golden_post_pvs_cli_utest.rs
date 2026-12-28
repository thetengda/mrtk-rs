//! upstream oracle: deterministic SouthPAN PVS post-processing correction input.
//! The reduced first-two-minute lane reuses the committed rtksvr PVS capture
//! derivatives; see tests/data/post_pvs/PROVENANCE.txt.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/post_pvs")
}

fn solution_rows(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .map(str::to_string)
        .collect()
}

fn assert_rows_equal(rust: &[String], oracle: &[String]) {
    if rust == oracle {
        return;
    }
    let mut detail = format!(
        "solution row mismatch: rust {} rows, oracle {} rows",
        rust.len(),
        oracle.len()
    );
    for (i, (r, o)) in rust.iter().zip(oracle.iter()).enumerate() {
        if r != o {
            detail.push_str(&format!("; first diff row {}: rust={r} oracle={o}", i + 1));
            break;
        }
    }
    panic!("{detail}");
}

#[test]
fn post_pvs296_first2min_matches_upstream_oracle() {
    let root = workspace_root();
    let data = data_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_pvs_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for file in [
        "pvs296_first2min.obs.gz",
        "pvs296_first2min.nav",
        "pvs296_first2min.sbs",
    ] {
        std::fs::copy(data.join(file), dir.join(file)).unwrap();
    }
    let config_text = std::fs::read_to_string(data.join("pvs_g5p3.template.toml"))
        .unwrap()
        .replace(
            "{{ATX}}",
            root.join("crates/mrtk-rtksvr/tests/data/rtksvr_pvs/igs14_L5copy.atx")
                .to_str()
                .unwrap(),
        );
    let config = dir.join("pvs_g5p3.toml");
    std::fs::write(&config, config_text).unwrap();
    let out = dir.join("out.pos");
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(format!("{}.stat", out.display()));

    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("post")
        .arg("-k")
        .arg(&config)
        .arg("-y")
        .arg("2")
        .arg("-o")
        .arg(&out)
        .arg(dir.join("pvs296_first2min.obs.gz"))
        .arg(dir.join("pvs296_first2min.nav"))
        .arg(dir.join("pvs296_first2min.sbs"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "post failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert_rows_equal(
        &solution_rows(&out),
        &solution_rows(&data.join("upstream_oracle.pos")),
    );
    assert_eq!(
        std::fs::read(format!("{}.stat", out.display())).unwrap(),
        std::fs::read(data.join("upstream_oracle.pos.stat")).unwrap(),
        "solution-status bytes differ from upstream"
    );
}
