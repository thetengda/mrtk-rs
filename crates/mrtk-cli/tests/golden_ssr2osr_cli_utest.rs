use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn gga_lat_lon(line: &str) -> (f64, f64) {
    let f: Vec<&str> = line.split(',').collect();
    let lat = f[2][..2].parse::<f64>().unwrap() + f[2][2..].parse::<f64>().unwrap() / 60.0;
    let lon = f[4][..3].parse::<f64>().unwrap() + f[4][3..].parse::<f64>().unwrap() / 60.0;
    (lat, lon)
}

fn assert_bytes_equal(label: &str, rust: &[u8], oracle: &[u8]) {
    if rust == oracle {
        return;
    }
    let rust_text = String::from_utf8_lossy(rust);
    let oracle_text = String::from_utf8_lossy(oracle);
    let rust_lines: Vec<&str> = rust_text.lines().collect();
    let oracle_lines: Vec<&str> = oracle_text.lines().collect();
    let mut detail = format!(
        "{label} byte mismatch: rust {} lines/{} bytes, oracle {} lines/{} bytes",
        rust_lines.len(),
        rust.len(),
        oracle_lines.len(),
        oracle.len()
    );
    for (i, (rline, oline)) in rust_lines.iter().zip(oracle_lines.iter()).enumerate() {
        if rline != oline {
            detail.push_str(&format!(
                "; first diff line {}: rust={rline} oracle={oline}",
                i + 1
            ));
            break;
        }
    }
    panic!("{detail}");
}

fn assert_reduced_upstream_oracle(config_name: &str, oracle_prefix: &str, lane: &str) {
    let root = workspace_root();
    let data = root.join("crates/mrtk-cli/tests/data/ssr2osr");
    let dir =
        std::env::temp_dir().join(format!("mrtk_ssr2osr_oracle_{lane}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("ssr2osr.nmea");
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(format!("{}.stat", out.display()));

    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&root)
        .arg("ssr2osr")
        .arg("-k")
        .arg(data.join(config_name))
        .arg("-ts")
        .arg("2019/08/27")
        .arg("16:00:00")
        .arg("-te")
        .arg("2019/08/27")
        .arg("16:59:59")
        .arg("-ti")
        .arg("1")
        .arg("-o")
        .arg(&out)
        .arg(root.join("crates/mrtk-cli/tests/data/vrs/0627239Q_120epoch.obs"))
        .arg(root.join("crates/mrtk-cli/tests/data/vrs/sept_2019239.nav"))
        .arg(root.join("crates/mrtk-ppprtk/tests/2019239Q.l6"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "ssr2osr failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let rust = std::fs::read(&out).unwrap();
    let oracle = std::fs::read(data.join(format!("{oracle_prefix}.nmea"))).unwrap();
    let rust_text = String::from_utf8_lossy(&rust);
    let gga: Vec<&str> = rust_text.lines().filter(|l| l.contains("GGA,")).collect();
    assert!(
        gga.len() >= 100,
        "official-shaped reduced lane emitted too few GGA sentences: {}",
        gga.len()
    );
    for line in gga.iter().take(5) {
        let (lat, lon) = gga_lat_lon(line);
        assert!((lat - 36.1036).abs() < 0.01, "lat {lat}");
        assert!((lon - 140.0863).abs() < 0.01, "lon {lon}");
    }
    assert_bytes_equal("nmea", &rust, &oracle);

    let stat_path = format!("{}.stat", out.display());
    let rust_stat = std::fs::read(&stat_path).unwrap();
    let oracle_stat = std::fs::read(data.join(format!("{oracle_prefix}.nmea.stat"))).unwrap();
    assert_bytes_equal("stat", &rust_stat, &oracle_stat);
}

#[test]
fn ssr2osr_2019_reduced_matches_upstream_oracle_and_official_shape() {
    assert_reduced_upstream_oracle("ssr2osr.toml", "upstream_oracle", "mode10");
}

#[test]
fn ssr2osr_fixed_2019_reduced_matches_upstream_oracle_and_official_shape() {
    assert_reduced_upstream_oracle("ssr2osr-fixed.toml", "upstream_oracle_fixed", "mode11");
}

#[test]
fn ssr2osr_stdout_matches_upstream_stdout_oracle() {
    let root = workspace_root();
    let data = root.join("crates/mrtk-cli/tests/data/ssr2osr");
    let dir = std::env::temp_dir().join(format!("mrtk_ssr2osr_stdout_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let root_text = root.to_string_lossy();
    let config = std::fs::read_to_string(data.join("ssr2osr.toml"))
        .unwrap()
        .replace("\"crates/", &format!("\"{root_text}/crates/"))
        .replace("\"tests/data/", &format!("\"{root_text}/tests/data/"));
    let config_path = dir.join("ssr2osr-stdout.toml");
    std::fs::write(&config_path, config).unwrap();
    let _ = std::fs::remove_file(dir.join(".stat"));

    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("ssr2osr")
        .arg("-k")
        .arg(&config_path)
        .arg("-ts")
        .arg("2019/08/27")
        .arg("16:00:00")
        .arg("-te")
        .arg("2019/08/27")
        .arg("16:59:59")
        .arg("-ti")
        .arg("1")
        .arg(root.join("crates/mrtk-cli/tests/data/vrs/0627239Q_120epoch.obs"))
        .arg(root.join("crates/mrtk-cli/tests/data/vrs/sept_2019239.nav"))
        .arg(root.join("crates/mrtk-ppprtk/tests/2019239Q.l6"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "ssr2osr stdout failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert_bytes_equal(
        "stdout nmea",
        &r.stdout,
        &std::fs::read(data.join("upstream_oracle.nmea")).unwrap(),
    );
    assert_bytes_equal(
        "stdout cwd stat",
        &std::fs::read(dir.join(".stat")).unwrap(),
        &std::fs::read(data.join("upstream_oracle.nmea.stat")).unwrap(),
    );
}
