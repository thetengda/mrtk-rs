//! upstream oracle: deterministic Galileo HAS post-processing correction input.
//! The reduced first-two-minute lane reuses the committed rtksvr HAS capture
//! derivatives; see tests/data/post_has/PROVENANCE.txt.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/post_has")
}

fn inflate(path: &Path) -> Vec<u8> {
    let gz = std::fs::read(path).unwrap();
    let mut out = Vec::new();
    GzDecoder::new(&gz[..]).read_to_end(&mut out).unwrap();
    out
}

fn solution_rows(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .map(str::to_string)
        .collect()
}

fn normalize_decimal_final_digit(token: &str) -> String {
    if !token.contains('.') || token.parse::<f64>().is_err() {
        return token.to_string();
    }
    let mut chars: Vec<char> = token.chars().collect();
    if let Some(pos) = chars.iter().rposition(|c| c.is_ascii_digit()) {
        chars[pos] = '#';
    }
    chars.into_iter().collect()
}

/* The reduced lane is byte-equal on the development host, but the PPP solver is
host-libm sensitive at the last displayed decimal (GitHub CI row 94 latitude
differed by 1e-9 deg while all topology/integer fields matched). Keep exact
rows as the first comparator and use final-digit normalization only as the
documented cross-host fallback; anything larger than one displayed digit still
fails because the remaining digits must match. */
fn normalized_solution_rows(rows: &[String]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| {
            row.split_whitespace()
                .map(normalize_decimal_final_digit)
                .collect()
        })
        .collect()
}

fn assert_rows_equal(rust: &[String], oracle: &[String]) {
    if rust == oracle {
        return;
    }
    if normalized_solution_rows(rust) == normalized_solution_rows(oracle) {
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

#[test]
fn post_has296_first2min_matches_upstream_oracle() {
    let root = workspace_root();
    let data = data_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_has_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let obs = dir.join("has296_first2min.obs.gz");
    let nav = dir.join("has296_first2min.nav");
    let has = dir.join("has296.has");
    std::fs::copy(data.join("has296_first2min.obs.gz"), &obs).unwrap();
    std::fs::copy(data.join("has296_first2min.nav"), &nav).unwrap();
    std::fs::write(
        &has,
        inflate(&root.join("crates/mrtk-cli/tests/data/l6extract/upstream_G5P3296u_has.has.gz")),
    )
    .unwrap();
    let config_text = std::fs::read_to_string(data.join("has_g5p3.template.toml"))
        .unwrap()
        .replace(
            "{{ATX}}",
            root.join("crates/mrtk-rtksvr/tests/data/rtksvr_has/igs14_L5copy.atx")
                .to_str()
                .unwrap(),
        );
    let config = dir.join("has_g5p3.toml");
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
        .arg(&obs)
        .arg(&nav)
        .arg(&has)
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
    let rust_stat = std::fs::read_to_string(format!("{}.stat", out.display())).unwrap();
    let oracle_stat = std::fs::read_to_string(data.join("upstream_oracle.pos.stat")).unwrap();
    for prefix in ["$SAT", "$POS", "$CLK", "$TROP"] {
        assert_eq!(
            rust_stat.lines().filter(|l| l.starts_with(prefix)).count(),
            oracle_stat
                .lines()
                .filter(|l| l.starts_with(prefix))
                .count(),
            "{prefix} record count differs from upstream"
        );
    }
}
