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

fn assert_strict_byte_equal_oracle(actual: &str, reference: &str) {
    let actual = normalize_program_date(actual);
    let reference = normalize_program_date(reference);
    let a: Vec<&str> = actual.lines().collect();
    let b: Vec<&str> = reference.lines().collect();
    assert_eq!(a.len(), b.len(), "line count differs");
    for (ix, (aa, bb)) in a.iter().zip(b.iter()).enumerate() {
        assert_eq!(aa, bb, "strict oracle line {} differs", ix + 1);
    }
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
    assert_strict_byte_equal_oracle(&actual, &reference);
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
    for (template, oracle, want, unwanted) in [
        (
            "ssr2obs.toml.template",
            "ref_l1ca_first46.obs",
            "J    6 C1C L1C C2X L2X C5X L5X",
            "J    6 C1X L1X C2X L2X C5X L5X",
        ),
        (
            "ssr2obs_l1cl5.toml.template",
            "ref_l1cl5_first46.obs",
            "J    6 C1X L1X C2X L2X C5X L5X",
            "J    6 C1C L1C C2X L2X C5X L5X",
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
        assert_strict_byte_equal_oracle(&actual, &reference);
        assert_eq!(
            actual.lines().filter(|line| line.starts_with('>')).count(),
            46,
            "upstream startup epoch count for {oracle}"
        );
    }
}

#[test]
fn ssr2obs_2025_correction_boundary_matches_upstream() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/ssr2obs2025");
    let support = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/ssr2obs")
        .canonicalize()
        .unwrap();
    let l6 =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work022/2025022Q.l6");
    let dir =
        std::env::temp_dir().join(format!("mrtk_ssr2obs2025_boundary_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(root.join("brdc_0627022Q.nav"), dir.join("input.nav")).unwrap();
    std::fs::copy(&l6, dir.join("input.l6")).unwrap();
    let conf_template = std::fs::read_to_string(root.join("ssr2obs_l1cl5.toml.template")).unwrap();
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
        .arg("16:54:48")
        .arg("-te")
        .arg("2025/01/22")
        .arg("16:54:52")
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
    let reference = std::fs::read_to_string(root.join("ref_l1cl5_boundary.obs")).unwrap();
    let actual = std::fs::read_to_string(&out).unwrap();
    assert_strict_byte_equal_oracle(&actual, &reference);
}

#[test]
fn ssr2obs_2025_rtcm3_boundary_matches_upstream_bytes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/ssr2obs2025");
    let support = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/ssr2obs")
        .canonicalize()
        .unwrap();
    let l6 =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work022/2025022Q.l6");
    let dir = std::env::temp_dir().join(format!(
        "mrtk_ssr2obs2025_rtcm3_boundary_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(root.join("brdc_0627022Q.nav"), dir.join("input.nav")).unwrap();
    std::fs::copy(&l6, dir.join("input.l6")).unwrap();
    let conf_template = std::fs::read_to_string(root.join("ssr2obs_l1cl5.toml.template")).unwrap();
    let conf = dir.join("ssr2obs.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", support.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("out.rtcm3");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("ssr2obs")
        .arg("-k")
        .arg(&conf)
        .arg("-ts")
        .arg("2025/01/22")
        .arg("16:54:48")
        .arg("-te")
        .arg("2025/01/22")
        .arg("16:54:52")
        .arg("-ti")
        .arg("1")
        .arg("-b")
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
    let reference = std::fs::read(root.join("ref_l1cl5_boundary.rtcm3")).unwrap();
    let actual = std::fs::read(&out).unwrap();
    assert_eq!(actual, reference, "RTCM3 binary output differs");
}

fn nmea_deg(value: &str) -> f64 {
    let v: f64 = value.parse().unwrap();
    let d = (v / 100.0).trunc();
    d + (v - d * 100.0) / 60.0
}

#[derive(Clone)]
struct NmeaGgaEpoch {
    time: String,
    lat_deg: f64,
    lon_deg: f64,
    ellipsoidal_h: f64,
    quality: u32,
}

fn parse_gga_epochs(text: &str) -> Vec<NmeaGgaEpoch> {
    text.lines()
        .filter(|line| line.contains("GGA,"))
        .map(|line| {
            let f: Vec<&str> = line.split(',').collect();
            let geoid = f.get(11).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            NmeaGgaEpoch {
                time: f[1].to_string(),
                lat_deg: nmea_deg(f[2]),
                lon_deg: nmea_deg(f[4]),
                ellipsoidal_h: f[9].parse::<f64>().unwrap() + geoid,
                quality: f[6].parse().unwrap(),
            }
        })
        .collect()
}

fn enu_error_m(reference: &NmeaGgaEpoch, actual: &NmeaGgaEpoch) -> [f64; 3] {
    let ref_llh = [
        reference.lat_deg.to_radians(),
        reference.lon_deg.to_radians(),
        reference.ellipsoidal_h,
    ];
    let actual_llh = [
        actual.lat_deg.to_radians(),
        actual.lon_deg.to_radians(),
        actual.ellipsoidal_h,
    ];
    let ref_xyz = mrtk_core::coord::pos2ecef(&ref_llh);
    let actual_xyz = mrtk_core::coord::pos2ecef(&actual_llh);
    let delta = [
        actual_xyz[0] - ref_xyz[0],
        actual_xyz[1] - ref_xyz[1],
        actual_xyz[2] - ref_xyz[2],
    ];
    mrtk_core::coord::ecef2enu(&ref_llh, &delta)
}

fn percentile_linear(values: &[f64], percentile: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = (sorted.len() - 1) as f64 * percentile / 100.0;
    let lo = rank.floor() as usize;
    let hi = rank.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        sorted[lo] + (sorted[hi] - sorted[lo]) * (rank - lo as f64)
    }
}

#[test]
fn ssr2obs_2025_l1cl5_downstream_reduced_official_regression() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/ssr2obs2025");
    let support = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/ssr2obs")
        .canonicalize()
        .unwrap();
    let aux = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream_replay/work022")
        .canonicalize()
        .unwrap();
    let l6 = aux.join("2025022Q.l6");
    let dir = std::env::temp_dir().join(format!(
        "mrtk_ssr2obs2025_downstream_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(root.join("brdc_0627022Q.nav"), dir.join("input.nav")).unwrap();
    std::fs::copy(&l6, dir.join("input.l6")).unwrap();

    let generation_template =
        std::fs::read_to_string(root.join("ssr2obs_l1cl5.toml.template")).unwrap();
    let generation_conf = dir.join("ssr2obs.toml");
    std::fs::write(
        &generation_conf,
        generation_template.replace("@D@", support.to_string_lossy().as_ref()),
    )
    .unwrap();
    let reference_obs = dir.join("selfref.obs");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("ssr2obs")
        .arg("-k")
        .arg(&generation_conf)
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
        .arg(&reference_obs)
        .arg("input.nav")
        .arg("input.l6")
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "2025 L1C+L5 generation failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    // The full-hour manual lane consumes the original BINEX rover stream. This
    // persistent reduced lane uses the committed upstream-generated first-minute
    // RINEX reduction of that stream so debug-build input scanning stays suitable
    // for the default workspace suite; the container reduction is a documented
    // test boundary, not a claim of full-hour BINEX downstream persistence.
    let vrs_template = std::fs::read_to_string(root.join("vrs_l1cl5.toml.template")).unwrap();
    let vrs_conf = dir.join("vrs.toml");
    std::fs::write(
        &vrs_conf,
        vrs_template
            .replace("@S@", support.to_string_lossy().as_ref())
            .replace("@A@", aux.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("self.nmea");
    let rover = root.join("0627022Q_first61.obs");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("post")
        .arg("-k")
        .arg(&vrs_conf)
        .arg("-ts")
        .arg("2025/01/22")
        .arg("16:00:00")
        .arg("-te")
        .arg("2025/01/22")
        .arg("16:01:00")
        .arg("-ti")
        .arg("1")
        .arg("-o")
        .arg(&out)
        .arg(&rover)
        .arg(dir.join("input.nav"))
        .arg(&reference_obs)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "2025 L1C+L5 downstream post failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let reference = std::fs::read_to_string(root.join("ref_l1cl5_vrs_first61.nmea")).unwrap();
    let actual = std::fs::read_to_string(&out).unwrap();
    let reference = parse_gga_epochs(&reference);
    let actual = parse_gga_epochs(&actual);
    assert_eq!(
        reference.len(),
        61,
        "reduced upstream reference epoch count"
    );
    assert_eq!(actual.len(), 61, "reduced downstream epoch count");
    for (reference, actual) in reference.iter().zip(actual.iter()) {
        assert_eq!(reference.time, actual.time, "NMEA epoch alignment");
    }
    let reference_q: String = reference.iter().map(|ep| ep.quality.to_string()).collect();
    let actual_q: String = actual.iter().map(|ep| ep.quality.to_string()).collect();
    assert_eq!(actual_q, reference_q, "reduced downstream quality sequence");

    let errors: Vec<[f64; 3]> = reference
        .iter()
        .zip(actual.iter())
        .map(|(reference, actual)| enu_error_m(reference, actual))
        .collect();
    let rms3d = (errors
        .iter()
        .map(|e| e[0] * e[0] + e[1] * e[1] + e[2] * e[2])
        .sum::<f64>()
        / errors.len() as f64)
        .sqrt();
    let max3d = errors
        .iter()
        .map(|e| (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt())
        .fold(0.0f64, f64::max);
    assert!(
        rms3d < 0.10,
        "official-shaped reduced compare RMS {rms3d} m exceeds 0.10 m"
    );
    assert!(
        max3d < 0.15,
        "reduced compare maximum {max3d} m exceeds startup bound"
    );

    let stat = std::fs::read_to_string(dir.join("self.nmea.stat")).unwrap();
    let mut freq = [0usize; 4];
    for line in stat.lines() {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() > 9 && f[0] == "$SAT" && f[3].starts_with('J') && f[9] == "1" {
            let index = f[4].parse::<usize>().unwrap();
            if index < freq.len() {
                freq[index] += 1;
            }
        }
    }
    assert!(freq[1] >= 100, "QZSS L1 valid-record count {}", freq[1]);
    assert_eq!(
        freq[2], 0,
        "QZSS must not use frequency 2 in the L1C+L5 lane"
    );
    assert!(
        freq[3] as f64 / freq[1] as f64 >= 0.95,
        "QZSS L5/L1 valid-record ratio {}/{}",
        freq[3],
        freq[1]
    );

    // GSI F5 960627.25.pos median at 2025/01/22, as reported by upstream
    // compare_nmea_abs.py: 36.10363331N 140.08631937E 69.8286m. The reduced
    // absolute gate evaluates only q=4 fixed epochs; the five startup q=5 epochs
    // are the convergence transient already pinned by the quality sequence.
    let truth_llh = [
        36.10363331f64.to_radians(),
        140.08631937f64.to_radians(),
        69.8286,
    ];
    let truth_xyz = mrtk_core::coord::pos2ecef(&truth_llh);
    let horizontal: Vec<f64> = actual
        .iter()
        .filter(|ep| ep.quality == 4)
        .map(|ep| {
            let xyz = mrtk_core::coord::pos2ecef(&[
                ep.lat_deg.to_radians(),
                ep.lon_deg.to_radians(),
                ep.ellipsoidal_h,
            ]);
            let enu = mrtk_core::coord::ecef2enu(
                &truth_llh,
                &[
                    xyz[0] - truth_xyz[0],
                    xyz[1] - truth_xyz[1],
                    xyz[2] - truth_xyz[2],
                ],
            );
            (enu[0] * enu[0] + enu[1] * enu[1]).sqrt()
        })
        .collect();
    assert_eq!(horizontal.len(), 56, "reduced fixed-epoch count");
    let p68 = percentile_linear(&horizontal, 68.0);
    let p95 = percentile_linear(&horizontal, 95.0);
    assert!(
        p68 < 0.085 && p95 < 0.085,
        "official-shaped reduced absolute gate failed: p68 {p68} m p95 {p95} m"
    );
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
