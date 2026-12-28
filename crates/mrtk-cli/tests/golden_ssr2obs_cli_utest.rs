use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/ssr2obs")
}

fn normalize_program_date(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.contains("PGM / RUN BY / DATE") {
                let mut out = String::new();
                out.push_str(&line[..20]);
                out.push_str("<DATE-NORMALIZED>");
                out.push_str(&line[60..]);
                out
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn observation_values(line: &str) -> Vec<Option<f64>> {
    let mut out = Vec::new();
    let mut start = 3usize;
    while start + 14 <= line.len() {
        let text = line[start..start + 14].trim();
        out.push(text.parse::<f64>().ok());
        start += 16;
    }
    out
}

fn assert_near_byte_equal_oracle(
    actual: &str,
    reference: &str,
    expected_body_rows: usize,
    min_exact_body_rows: usize,
) {
    let actual = normalize_program_date(actual);
    let reference = normalize_program_date(reference);
    let a: Vec<&str> = actual.lines().collect();
    let b: Vec<&str> = reference.lines().collect();
    assert_eq!(a.len(), b.len(), "line count differs");
    let mut exact_body = 0usize;
    let mut total_body = 0usize;
    for (ix, (aa, bb)) in a.iter().zip(b.iter()).enumerate() {
        let body = matches!(aa.as_bytes().first(), Some(b'G' | b'E' | b'J'))
            && aa.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
        if !body {
            assert_eq!(aa, bb, "header/epoch line {} differs", ix + 1);
            continue;
        }
        total_body += 1;
        if aa == bb {
            exact_body += 1;
            continue;
        }
        assert_eq!(
            &aa[..3],
            &bb[..3],
            "satellite row order differs at line {}",
            ix + 1
        );
        let av = observation_values(aa);
        let bv = observation_values(bb);
        assert_eq!(
            av.len(),
            bv.len(),
            "observation width differs at line {}",
            ix + 1
        );
        for (av, bv) in av.iter().zip(bv.iter()) {
            match (av, bv) {
                (Some(av), Some(bv)) => assert!(
                    (av - bv).abs() <= 0.0011,
                    "numeric residual exceeds one display digit at line {}: {aa} vs {bb}",
                    ix + 1
                ),
                (None, None) => {}
                _ => panic!(
                    "blank observation layout differs at line {}: {aa} vs {bb}",
                    ix + 1
                ),
            }
        }
    }
    assert_eq!(total_body, expected_body_rows, "upstream body row count");
    assert!(
        exact_body >= min_exact_body_rows,
        "byte-equal body rows regressed: {exact_body}/{total_body}"
    );
}

#[test]
fn ssr2obs_first_epochs_match_upstream() {
    let root = fixture_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_ssr2obs_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-ppprtk/tests/sept_2019239.nav"),
        dir.join("input.nav"),
    )
    .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-ppprtk/tests/2019239Q.l6"),
        dir.join("input.l6"),
    )
    .unwrap();
    let conf_template = std::fs::read_to_string(root.join("ssr2obs.toml.template")).unwrap();
    let conf = dir.join("ssr2obs.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", root.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("out.obs");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("ssr2obs")
        .arg("-k")
        .arg(&conf)
        .arg("-ts")
        .arg("2019/08/27")
        .arg("16:00:00")
        .arg("-te")
        .arg("2019/08/27")
        .arg("16:01:00")
        .arg("-ti")
        .arg("1")
        .arg("-r")
        .arg("-o")
        .arg(&out)
        .arg("input.nav")
        .arg("input.l6")
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let reference = std::fs::read_to_string(root.join("ref_first46.obs")).unwrap();
    let actual = std::fs::read_to_string(&out).unwrap();
    assert_near_byte_equal_oracle(&actual, &reference, 506, 503);
    assert_eq!(
        actual.lines().filter(|line| line.starts_with('>')).count(),
        46,
        "upstream startup epoch count"
    );
}

#[test]
fn ssr2obs_2025_l1_variants_match_upstream() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/ssr2obs2025");
    let support = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/ssr2obs")
        .canonicalize()
        .unwrap();
    let l6 =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work022/2025022Q.l6");
    for (template, oracle, want, unwanted, min_exact) in [
        (
            "ssr2obs.toml.template",
            "ref_l1ca_first46.obs",
            "J    6 C1C L1C C2X L2X C5X L5X",
            "J    6 C1X L1X C2X L2X C5X L5X",
            640,
        ),
        (
            "ssr2obs_l1cl5.toml.template",
            "ref_l1cl5_first46.obs",
            "J    6 C1X L1X C2X L2X C5X L5X",
            "J    6 C1C L1C C2X L2X C5X L5X",
            644,
        ),
    ] {
        let dir = std::env::temp_dir().join(format!(
            "mrtk_ssr2obs2025_{}_{}",
            std::process::id(),
            oracle
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(root.join("brdc_0627022Q.nav"), dir.join("input.nav")).unwrap();
        std::fs::copy(&l6, dir.join("input.l6")).unwrap();
        let conf_template = std::fs::read_to_string(root.join(template)).unwrap();
        let conf = dir.join("ssr2obs.toml");
        std::fs::write(
            &conf,
            conf_template.replace("@D@", support.to_string_lossy().as_ref()),
        )
        .unwrap();
        let out = dir.join("out.obs");
        let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
            .current_dir(&dir)
            .arg("ssr2obs")
            .arg("-k")
            .arg(&conf)
            .arg("-ts")
            .arg("2025/01/22")
            .arg("16:00:00")
            .arg("-te")
            .arg("2025/01/22")
            .arg("16:01:00")
            .arg("-ti")
            .arg("1")
            .arg("-r")
            .arg("-o")
            .arg(&out)
            .arg("input.nav")
            .arg("input.l6")
            .output()
            .unwrap();
        assert!(
            r.status.success(),
            "cli failed for {oracle}: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        let reference = std::fs::read_to_string(root.join(oracle)).unwrap();
        let actual = std::fs::read_to_string(&out).unwrap();
        assert!(
            actual.lines().any(|line| line.starts_with(want)),
            "missing selected QZSS L1 type header in {oracle}"
        );
        assert!(
            !actual.lines().any(|line| line.starts_with(unwanted)),
            "unselected QZSS L1 type header emitted in {oracle}"
        );
        assert_near_byte_equal_oracle(&actual, &reference, 644, min_exact);
        assert_eq!(
            actual.lines().filter(|line| line.starts_with('>')).count(),
            46,
            "upstream startup epoch count for {oracle}"
        );
    }
}

fn nmea_deg(value: &str) -> f64 {
    let v: f64 = value.parse().unwrap();
    let d = (v / 100.0).trunc();
    d + (v - d * 100.0) / 60.0
}

#[test]
fn ssr2obs_output_closes_self_generated_vrs_rtk_lane() {
    let root = fixture_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_ssr2obs_selfvrs_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let nav_src =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-ppprtk/tests/sept_2019239.nav");
    std::fs::copy(&nav_src, dir.join("input.nav")).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-ppprtk/tests/2019239Q.l6"),
        dir.join("input.l6"),
    )
    .unwrap();
    let conf_template = std::fs::read_to_string(root.join("ssr2obs.toml.template")).unwrap();
    let conf = dir.join("ssr2obs.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", root.to_string_lossy().as_ref()),
    )
    .unwrap();
    let reference_obs = dir.join("selfref.obs");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("ssr2obs")
        .arg("-k")
        .arg(&conf)
        .arg("-ts")
        .arg("2019/08/27")
        .arg("16:00:00")
        .arg("-te")
        .arg("2019/08/27")
        .arg("16:01:00")
        .arg("-ti")
        .arg("1")
        .arg("-r")
        .arg("-o")
        .arg(&reference_obs)
        .arg("input.nav")
        .arg("input.l6")
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "generation failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let out = dir.join("self.nmea");
    let rover = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/vrs/0627239Q_120epoch.obs");
    let vrs_conf = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/vrs/vrs.toml");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("post")
        .arg("-k")
        .arg(&vrs_conf)
        .arg("-ts")
        .arg("2019/08/27")
        .arg("16:00:00")
        .arg("-te")
        .arg("2019/08/27")
        .arg("16:01:00")
        .arg("-ti")
        .arg("1")
        .arg("-o")
        .arg(&out)
        .arg(&rover)
        .arg(&nav_src)
        .arg(&reference_obs)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "self-generated vrs post failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let text = std::fs::read_to_string(&out).unwrap();
    let gga: Vec<Vec<String>> = text
        .lines()
        .filter(|line| line.contains("GGA,"))
        .map(|line| line.split(',').map(str::to_string).collect())
        .collect();
    assert_eq!(gga.len(), 41, "self-generated downstream epoch count");
    let qualities: String = gga.iter().map(|f| f[6].as_str()).collect();
    assert_eq!(
        qualities,
        format!("55555{}", "4".repeat(36)),
        "self-generated downstream convergence sequence"
    );
    let q4: Vec<_> = gga.iter().filter(|f| f[6] == "4").collect();
    let mlat = q4.iter().map(|f| nmea_deg(&f[2])).sum::<f64>() / q4.len() as f64;
    let mlon = q4.iter().map(|f| nmea_deg(&f[4])).sum::<f64>() / q4.len() as f64;
    let mh = q4
        .iter()
        .map(|f| f[9].parse::<f64>().unwrap() + f[11].parse::<f64>().unwrap())
        .sum::<f64>()
        / q4.len() as f64;
    let lat_m = (mlat - 36.1036338527778) * 111_000.0;
    let lon_m = (mlon - 140.086318405556) * 111_000.0 * mlat.to_radians().cos();
    assert!(
        (lat_m * lat_m + lon_m * lon_m).sqrt() < 0.02,
        "self-generated downstream horizontal bias {lat_m},{lon_m} m"
    );
    assert!(
        (mh - 69.77042).abs() < 0.12,
        "self-generated downstream ellipsoidal-height bias {} m",
        mh - 69.77042
    );
    let max_dispersion = q4
        .iter()
        .map(|f| {
            let dlat = (nmea_deg(&f[2]) - mlat) * 111_000.0;
            let dlon = (nmea_deg(&f[4]) - mlon) * 111_000.0 * mlat.to_radians().cos();
            let dh = f[9].parse::<f64>().unwrap() + f[11].parse::<f64>().unwrap() - mh;
            (dlat * dlat + dlon * dlon + dh * dh).sqrt()
        })
        .fold(0.0f64, f64::max);
    assert!(
        max_dispersion < 0.05,
        "self-generated downstream fixed-solution dispersion {max_dispersion} m"
    );
}
