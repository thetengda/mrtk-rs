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

fn decimal_tokens_within_one_final_digit(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if !a.contains('.') || !b.contains('.') {
        return false;
    }
    let (Ok(av), Ok(bv)) = (a.parse::<f64>(), b.parse::<f64>()) else {
        return false;
    };
    let decimals = a
        .split_once('.')
        .map(|(_, frac)| frac.trim_end().len())
        .unwrap_or(0);
    let unit = 10f64.powi(-(decimals as i32));
    (av - bv).abs() <= unit * 1.0000001
}

fn split_tokens(row: &str, delimiter: Option<char>) -> Vec<&str> {
    match delimiter {
        Some(d) => row.split(d).collect(),
        None => row.split_whitespace().collect(),
    }
}

/* The reduced lane is byte-equal on the development host, but PPP solver
numerics are host-sensitive at the last displayed decimal. GitHub CI exposed a
1e-9 degree rollover (`...269` versus `...270`), so digit masking is not enough.
Exact rows remain the first comparator; this fallback permits at most one unit
in the last displayed decimal of numeric fields while requiring row topology,
integer fields, and all higher-order digits to agree. */
fn rows_within_one_final_digit(
    rust: &[String],
    oracle: &[String],
    delimiter: Option<char>,
) -> bool {
    rust.len() == oracle.len()
        && rust.iter().zip(oracle.iter()).all(|(r, o)| {
            let rt = split_tokens(r, delimiter);
            let ot = split_tokens(o, delimiter);
            rt.len() == ot.len()
                && rt
                    .iter()
                    .zip(ot.iter())
                    .all(|(a, b)| *a == *b || decimal_tokens_within_one_final_digit(a, b))
        })
}

fn assert_rows_equal(rust: &[String], oracle: &[String]) {
    if rust == oracle {
        return;
    }
    if rows_within_one_final_digit(rust, oracle, None) {
        eprintln!(
            "solution rows differ only in final decimal digits on this host (rust {} rows)",
            rust.len()
        );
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

fn assert_stat_equal(rust: &[u8], oracle: &[u8]) {
    if rust == oracle {
        return;
    }
    let rust_lines = String::from_utf8(rust.to_vec())
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect::<Vec<_>>();
    let oracle_lines = String::from_utf8(oracle.to_vec())
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect::<Vec<_>>();
    if rows_within_one_final_digit(&rust_lines, &oracle_lines, Some(',')) {
        eprintln!("solution-status rows differ only in final decimal digits on this host");
        return;
    }
    assert_eq!(
        rust_lines, oracle_lines,
        "solution-status rows differ from upstream"
    );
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
    assert_stat_equal(
        &std::fs::read(format!("{}.stat", out.display())).unwrap(),
        &std::fs::read(data.join("upstream_oracle.pos.stat")).unwrap(),
    );
}
