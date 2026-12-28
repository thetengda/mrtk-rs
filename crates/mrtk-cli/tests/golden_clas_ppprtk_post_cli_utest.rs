//! upstream `claslib_ppp_rtk_2ch` post-processing oracle.
//!
//! The fixture is a self-contained first-minute reduction of the upstream
//! 2025/157 dual-channel CLAS lane at b9bf8206. The BINEX input is cut at a
//! whole-frame boundary, each L6 file keeps its first 100 fixed-size frames,
//! and the ERP file keeps the terminal row needed by upstream's beyond-table
//! rate extrapolation for this date. The receiver ANTEX block keeps only the
//! frequencies used by the configured signals; both the fixture oracle and
//! this test use that same reduced resource set. Every file is below the
//! repository 1 MiB test-data limit, and the complete fixture is below 1 MiB.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug)]
struct Gga {
    lat: f64,
    lon: f64,
    h: f64,
    q: i32,
    ns: i32,
    age: f64,
    refid: String,
}

fn nmea_angle(v: &str, hemi: &str, lon: bool) -> f64 {
    let deg_digits = if lon { 3 } else { 2 };
    let deg: f64 = v[..deg_digits].parse().unwrap();
    let min: f64 = v[deg_digits..].parse().unwrap();
    let mut out = deg + min / 60.0;
    if hemi == "S" || hemi == "W" {
        out = -out;
    }
    out
}

fn parse_gga(path: &Path) -> BTreeMap<String, Gga> {
    let mut out = BTreeMap::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let line = line.split('*').next().unwrap_or("");
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 15 || (f[0] != "$GNGGA" && f[0] != "$GPGGA") {
            continue;
        }
        let q: i32 = f[6].parse().unwrap_or(0);
        if q == 0 || f[2].is_empty() || f[4].is_empty() {
            continue;
        }
        out.insert(
            f[1].to_string(),
            Gga {
                lat: nmea_angle(f[2], f[3], false),
                lon: nmea_angle(f[4], f[5], true),
                h: f[9].parse().unwrap(),
                q,
                ns: f[7].parse().unwrap(),
                age: f[13].parse().unwrap_or(0.0),
                refid: f[14].to_string(),
            },
        );
    }
    out
}

fn blh2xyz(lat: f64, lon: f64, h: f64) -> [f64; 3] {
    const A: f64 = 6378137.0;
    const E2: f64 = 6.6943799901413165e-3;
    let (slat, clat) = lat.to_radians().sin_cos();
    let (slon, clon) = lon.to_radians().sin_cos();
    let n = A / (1.0 - E2 * slat * slat).sqrt();
    [
        (n + h) * clat * clon,
        (n + h) * clat * slon,
        (n * (1.0 - E2) + h) * slat,
    ]
}

fn xyz2enu(dx: [f64; 3], lat: f64, lon: f64) -> [f64; 3] {
    let (slat, clat) = lat.to_radians().sin_cos();
    let (slon, clon) = lon.to_radians().sin_cos();
    [
        -slon * dx[0] + clon * dx[1],
        -slat * clon * dx[0] - slat * slon * dx[1] + clat * dx[2],
        clat * clon * dx[0] + clat * slon * dx[1] + slat * dx[2],
    ]
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/claspost2ch")
}

fn validate_stat_oracle(reference: &Path, test: &Path, min_exact_sat: usize) {
    use std::collections::{BTreeSet, HashMap};
    let ref_lines: Vec<String> = std::fs::read_to_string(reference)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let test_lines: Vec<String> = std::fs::read_to_string(test)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let count = |lines: &[String], tag: &str| lines.iter().filter(|l| l.starts_with(tag)).count();
    assert_eq!(
        count(&test_lines, "$POS,"),
        count(&ref_lines, "$POS,"),
        "state $POS epoch count"
    );
    assert_eq!(
        count(&test_lines, "$VELACC,"),
        count(&ref_lines, "$VELACC,"),
        "state $VELACC epoch count"
    );
    let keyed = |lines: &[String], tag: &str, sat_field: usize, freq: bool| {
        let mut map = HashMap::new();
        for line in lines.iter().filter(|l| l.starts_with(tag)) {
            let f: Vec<&str> = line.split(',').collect();
            let key = if freq {
                (f[2].to_string(), f[3].to_string(), f[4].to_string())
            } else {
                (f[2].to_string(), f[sat_field].to_string(), String::new())
            };
            map.insert(key, line.clone());
        }
        map
    };
    let ref_sat = keyed(&ref_lines, "$SAT,", 3, true);
    let test_sat = keyed(&test_lines, "$SAT,", 3, true);
    let ref_keys: BTreeSet<_> = ref_sat.keys().cloned().collect();
    let test_keys: BTreeSet<_> = test_sat.keys().cloned().collect();
    let missing: Vec<_> = ref_keys.difference(&test_keys).collect();
    let extra: Vec<_> = test_keys.difference(&ref_keys).collect();
    assert!(
        missing.is_empty(),
        "missing upstream $SAT keys: {missing:?}"
    );
    assert!(
        extra.len() <= 3
            && extra
                .iter()
                .all(|(tow, sat, _)| *tow == "504000.000" && sat == "G07"),
        "unexpected extra $SAT topology keys: {extra:?}"
    );
    let exact = ref_sat
        .iter()
        .filter(|(key, line)| test_sat.get(*key) == Some(*line))
        .count();
    assert!(
        exact >= min_exact_sat,
        "exact $SAT records {exact} below gate {min_exact_sat}"
    );
    let ref_ion = keyed(&ref_lines, "$ION,", 4, false);
    let test_ion = keyed(&test_lines, "$ION,", 4, false);
    let ref_ion_keys: BTreeSet<_> = ref_ion.keys().cloned().collect();
    let test_ion_keys: BTreeSet<_> = test_ion.keys().cloned().collect();
    let missing_ion: Vec<_> = ref_ion_keys.difference(&test_ion_keys).collect();
    let extra_ion: Vec<_> = test_ion_keys.difference(&ref_ion_keys).collect();
    assert!(
        missing_ion.is_empty(),
        "missing upstream $ION keys: {missing_ion:?}"
    );
    assert!(
        extra_ion.len() <= 1
            && extra_ion
                .iter()
                .all(|(tow, sat, _)| *tow == "504000.000" && sat == "G07"),
        "unexpected extra $ION topology keys: {extra_ion:?}"
    );
}

fn run_case(
    te: &str,
    oracle_name: &str,
    stat_oracle_name: &str,
    min_exact_sat: usize,
    rms_gate: f64,
    max_gate: f64,
) {
    let root = fixture_dir();
    let dir = std::env::temp_dir().join(format!(
        "mrtk_claspost_{}_{}",
        te.replace(':', ""),
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let conf_template = std::fs::read_to_string(root.join("rnx2rtkp.toml.template")).unwrap();
    let conf = dir.join("rnx2rtkp.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", root.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("out.nmea");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .arg("post")
        .arg("-k")
        .arg(&conf)
        .arg("-ts")
        .arg("2025/06/06")
        .arg("20:00:00")
        .arg("-te")
        .arg("2025/06/06")
        .arg(te)
        .arg("-ti")
        .arg("1")
        .arg("-l6msg")
        .arg("1")
        .arg("-y")
        .arg("2")
        .arg("-o")
        .arg(&out)
        .arg(root.join("0627157U_1min.bnx"))
        .arg(root.join("0627157U.nav"))
        .arg(root.join("2025157U_ch1_100s.l6"))
        .arg(root.join("2025157U_ch2_100s.l6"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let reference = parse_gga(&root.join(oracle_name));
    let test = parse_gga(&out);
    assert_eq!(test.len(), reference.len(), "solution epoch count");
    let keys: Vec<&String> = reference.keys().collect();
    let mut missing = 0usize;
    let (mut se2, mut sn2, mut su2) = (0.0, 0.0, 0.0);
    let mut max3d = 0.0f64;
    let mut common = 0usize;
    for key in keys {
        let Some(t) = test.get(key) else {
            missing += 1;
            continue;
        };
        let r = &reference[key];
        assert_eq!(t.q, r.q, "quality sequence mismatch at {key}");
        assert_eq!(t.ns, r.ns, "satellite-count sequence mismatch at {key}");
        assert_eq!(t.refid, r.refid, "NMEA refid mismatch at {key}");
        let rx = blh2xyz(r.lat, r.lon, r.h);
        let tx = blh2xyz(t.lat, t.lon, t.h);
        let enu = xyz2enu([tx[0] - rx[0], tx[1] - rx[1], tx[2] - rx[2]], r.lat, r.lon);
        se2 += enu[0] * enu[0];
        sn2 += enu[1] * enu[1];
        su2 += enu[2] * enu[2];
        max3d = max3d.max((enu[0] * enu[0] + enu[1] * enu[1] + enu[2] * enu[2]).sqrt());
        common += 1;
    }
    assert_eq!(missing, 0, "missing epochs");
    assert!(common > 0);
    let rms3d = ((se2 + sn2 + su2) / common as f64).sqrt();
    assert!(
        rms3d < rms_gate,
        "3D RMS {rms3d:.6}m exceeds the tight oracle gate"
    );
    assert!(
        max3d < max_gate,
        "3D maximum {max3d:.6}m exceeds the tight oracle gate"
    );
    validate_stat_oracle(
        &root.join(stat_oracle_name),
        &out.with_extension("nmea.stat"),
        min_exact_sat,
    );
}

fn fixture_sf_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/claspostsf")
}

#[test]
fn post_clas_ppprtk_sf_first_minute_matches_upstream() {
    let root = fixture_sf_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_claspost_sf_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let conf_template = std::fs::read_to_string(root.join("rnx2rtkp_sf.toml.template")).unwrap();
    let conf = dir.join("rnx2rtkp_sf.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", root.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("out_sf.nmea");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .arg("post")
        .arg("-k")
        .arg(&conf)
        .arg("-ts")
        .arg("2019/08/27")
        .arg("16:00:00")
        .arg("-te")
        .arg("2019/08/27")
        .arg("16:01:18")
        .arg("-ti")
        .arg("1")
        .arg("-o")
        .arg(&out)
        .arg(root.join("0627239Q_70epoch.bnx"))
        .arg(root.join("sept_2019239_trim.nav"))
        .arg(root.join("2019239Q_100s.l6"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let reference = parse_gga(&root.join("ref_sf_first59.nmea"));
    let test = parse_gga(&out);
    assert_eq!(test.len(), reference.len(), "solution epoch count");
    assert_eq!(reference.len(), 59, "reduced upstream oracle epoch count");
    let mut sum2_all = 0.0;
    let mut sum2_after5 = 0.0;
    let mut max_all = 0.0f64;
    let mut max_after5 = 0.0f64;
    let mut common_after5 = 0usize;
    for (idx, (key, reference_row)) in reference.iter().enumerate() {
        let test_row = test
            .get(key)
            .unwrap_or_else(|| panic!("missing solution epoch {key}"));
        assert_eq!(test_row.q, reference_row.q, "quality mismatch at {key}");
        assert_eq!(
            test_row.ns, reference_row.ns,
            "satellite-count mismatch at {key}"
        );
        assert_eq!(
            test_row.refid, reference_row.refid,
            "NMEA refid mismatch at {key}"
        );
        let rx = blh2xyz(reference_row.lat, reference_row.lon, reference_row.h);
        let tx = blh2xyz(test_row.lat, test_row.lon, test_row.h);
        let enu = xyz2enu(
            [tx[0] - rx[0], tx[1] - rx[1], tx[2] - rx[2]],
            reference_row.lat,
            reference_row.lon,
        );
        let d2 = enu[0] * enu[0] + enu[1] * enu[1] + enu[2] * enu[2];
        sum2_all += d2;
        max_all = max_all.max(d2.sqrt());
        if idx >= 5 {
            sum2_after5 += d2;
            max_after5 = max_after5.max(d2.sqrt());
            common_after5 += 1;
        }
    }
    let rms_all = (sum2_all / reference.len() as f64).sqrt();
    let rms_after5 = (sum2_after5 / common_after5 as f64).sqrt();
    assert!(
        rms_all < 0.035,
        "full reduced-lane 3D RMS {rms_all:.6}m exceeds oracle gate"
    );
    assert!(
        max_all < 0.120,
        "full reduced-lane 3D maximum {max_all:.6}m exceeds oracle gate"
    );
    assert!(
        rms_after5 < 0.015,
        "post-convergence 3D RMS {rms_after5:.6}m exceeds oracle gate"
    );
    assert!(
        max_after5 < 0.030,
        "post-convergence 3D maximum {max_after5:.6}m exceeds oracle gate"
    );
}

fn fixture_l1cl5_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/claspostl1cl5")
}

fn keyed_j03_sat_rows(path: &Path) -> BTreeMap<(String, String, String), String> {
    let mut rows = BTreeMap::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() > 4 && f[0] == "$SAT" && f[3] == "J03" {
            rows.insert(
                (f[1].to_string(), f[2].to_string(), f[4].to_string()),
                line.to_string(),
            );
        }
    }
    rows
}

#[test]
fn post_clas_ppprtk_l1cl5_j03_residuals_match_upstream() {
    let root = fixture_l1cl5_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_claspost_l1cl5_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let conf_template = std::fs::read_to_string(root.join("rnx2rtkp_l1cl5.toml.template")).unwrap();
    let conf = dir.join("rnx2rtkp_l1cl5.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", root.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("out_l1cl5.nmea");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .arg("post")
        .arg("-k")
        .arg(&conf)
        .arg("-ts")
        .arg("2025/01/22")
        .arg("16:00:00")
        .arg("-te")
        .arg("2025/01/22")
        .arg("16:01:10")
        .arg("-ti")
        .arg("1")
        .arg("-o")
        .arg(&out)
        .arg(root.join("0627022Q_75epoch.bnx"))
        .arg(root.join("2025022Q_100s.l6"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let reference = parse_gga(&root.join("ref_l1cl5_first71.nmea"));
    let test = parse_gga(&out);
    assert_eq!(reference.len(), 71, "reduced upstream oracle epoch count");
    assert_eq!(test.len(), reference.len(), "solution epoch count");
    for (time, reference_row) in &reference {
        let test_row = test
            .get(time)
            .unwrap_or_else(|| panic!("missing solution epoch {time}"));
        assert_eq!(test_row.q, reference_row.q, "quality mismatch at {time}");
        assert_eq!(
            test_row.ns, reference_row.ns,
            "satellite-count mismatch at {time}"
        );
    }

    let reference_rows = keyed_j03_sat_rows(&root.join("ref_l1cl5_first71.nmea.stat"));
    let test_rows = keyed_j03_sat_rows(&out.with_extension("nmea.stat"));
    assert_eq!(
        reference_rows.len(),
        213,
        "71 epochs x 3 QZSS frequencies in upstream oracle"
    );
    assert_eq!(
        test_rows.keys().collect::<Vec<_>>(),
        reference_rows.keys().collect::<Vec<_>>(),
        "J03 $SAT topology"
    );
    let mismatches: Vec<_> = reference_rows
        .iter()
        .filter(|(key, line)| test_rows.get(*key) != Some(*line))
        .map(|(key, line)| (key.clone(), line.clone(), test_rows[key].clone()))
        .collect();
    assert!(
        mismatches.is_empty(),
        "J03 residual rows differ; first mismatch: {:?}",
        mismatches.first()
    );
}

#[test]
fn post_clas_ppprtk_l1cl5_rinex_chain_matches_upstream() {
    let root = fixture_l1cl5_dir();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/ssr2obs2025");
    let dir =
        std::env::temp_dir().join(format!("mrtk_claspost_l1cl5_rinex_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let conf_template = std::fs::read_to_string(root.join("rnx2rtkp_l1cl5.toml.template")).unwrap();
    let conf = dir.join("rnx2rtkp_l1cl5.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", root.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("out_l1cl5_rinex.nmea");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .arg("post")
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
        .arg("-o")
        .arg(&out)
        .arg(source.join("0627022Q_first61.obs"))
        .arg(source.join("brdc_0627022Q.nav"))
        .arg(root.join("2025022Q_100s.l6"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert_eq!(
        std::fs::read(&out).unwrap(),
        std::fs::read(root.join("ref_l1cl5_rinex_first61.nmea")).unwrap(),
        "upstream RINEX-input PPP-RTK solution bytes differ"
    );
}

fn fixture_f9p_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/claspostf9p")
}

#[test]
fn post_clas_ppprtk_f9p_startup_single_epochs_match_upstream() {
    let root = fixture_f9p_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_claspost_f9p_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let conf_template = std::fs::read_to_string(root.join("rnx2rtkp_f9p.toml.template")).unwrap();
    let conf = dir.join("rnx2rtkp_f9p.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", root.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("out_f9p.nmea");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .arg("post")
        .arg("-k")
        .arg(&conf)
        .arg("-o")
        .arg(&out)
        .arg(root.join("F9P0121a_100epoch.obs"))
        .arg(root.join("F9P0121a.nav"))
        .arg(root.join("2026121A_120s.l6"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let reference = std::fs::read_to_string(root.join("ref_f9p_first100.nmea")).unwrap();
    let actual = std::fs::read_to_string(&out).unwrap();
    assert_eq!(
        actual, reference,
        "upstream startup single/float transition output differs"
    );
    let rows = parse_gga(&out);
    assert_eq!(rows.len(), 100, "upstream epoch count");
    assert_eq!(
        rows.values().filter(|row| row.q == 1).count(),
        60,
        "correction-startup minute must be SOLQ_SINGLE"
    );
    assert!(
        rows.values()
            .filter(|row| row.q == 1)
            .all(|row| row.refid == "0000"),
        "pre-correction epochs must not carry the CLAS refid"
    );
    assert_eq!(
        rows.values().filter(|row| row.q == 5).count(),
        40,
        "post-startup reduced lane must reach SOLQ_FLOAT"
    );
}

#[test]
fn post_clas_ppprtk_2ch_first_epochs_match_upstream() {
    run_case(
        "20:00:10",
        "ref_2ch_first11.nmea",
        "ref_2ch_first11.nmea.stat",
        400,
        0.020,
        0.035,
    );
}

#[test]
#[ignore = "13 s in a debug build; the 11-epoch default lane covers the same integration surface"]
fn post_clas_ppprtk_2ch_first_minute_matches_upstream() {
    run_case(
        "20:01:00",
        "ref_2ch_first61.nmea",
        "ref_2ch_first61.nmea.stat",
        2200,
        0.010,
        0.040,
    );
}

struct CompareMetrics {
    missing: usize,
    rms3d: f64,
    ref_fix_rate: f64,
    test_fix_rate: f64,
}

fn compare_nmea_metrics(
    reference: &BTreeMap<String, Gga>,
    test: &BTreeMap<String, Gga>,
) -> CompareMetrics {
    let mut missing = 0usize;
    let mut sum2 = 0.0;
    let mut common = 0usize;
    let mut ref_fix = 0usize;
    let mut test_fix = 0usize;
    for (key, r) in reference {
        if r.q == 1 || r.q == 4 {
            ref_fix += 1;
        }
        let Some(t) = test.get(key) else {
            missing += 1;
            continue;
        };
        if t.q == 1 || t.q == 4 {
            test_fix += 1;
        }
        let rx = blh2xyz(r.lat, r.lon, r.h);
        let tx = blh2xyz(t.lat, t.lon, t.h);
        let enu = xyz2enu([tx[0] - rx[0], tx[1] - rx[1], tx[2] - rx[2]], r.lat, r.lon);
        sum2 += enu[0] * enu[0] + enu[1] * enu[1] + enu[2] * enu[2];
        common += 1;
    }
    assert!(common > 0, "no common NMEA epochs");
    CompareMetrics {
        missing,
        rms3d: (sum2 / common as f64).sqrt(),
        ref_fix_rate: ref_fix as f64 / reference.len() as f64 * 100.0,
        test_fix_rate: test_fix as f64 / reference.len() as f64 * 100.0,
    }
}

fn run_post(conf: &Path, out: &Path, inputs: &[PathBuf]) {
    run_post_window(
        conf,
        out,
        inputs,
        "1",
        "2025/06/06",
        "20:00:00",
        "2025/06/06",
        "20:59:59",
    );
}

fn run_post_window(
    conf: &Path,
    out: &Path,
    inputs: &[PathBuf],
    tint: &str,
    ts_date: &str,
    ts_time: &str,
    te_date: &str,
    te_time: &str,
) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mrtk"));
    cmd.arg("post")
        .arg("-k")
        .arg(conf)
        .arg("-ts")
        .arg(ts_date)
        .arg(ts_time)
        .arg("-te")
        .arg(te_date)
        .arg(te_time)
        .arg("-ti")
        .arg(tint)
        .arg("-l6msg")
        .arg("1")
        .arg("-y")
        .arg("2")
        .arg("-o")
        .arg(out);
    for input in inputs {
        cmd.arg(input);
    }
    let r = cmd.output().unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );
}

fn external_claslib_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("MRTK_CLASLIB_DIR") {
        return PathBuf::from(dir);
    }
    Path::new(&std::env::var("HOME").unwrap()).join(".cache/mrtk-rs-data/claslib")
}

#[test]
#[ignore = "full-hour external-data lane; run in release with MRTK_CLASLIB_DIR or ~/.cache/mrtk-rs-data/claslib"]
fn post_clas_ppprtk_l6mrg_1file_matches_upstream() {
    let data = external_claslib_dir();
    for name in [
        "0627157U.bnx",
        "0627157U.nav",
        "2025157U_ch1.l6",
        "2025157U_ch2.l6",
        "ref_L6_2CH.nmea",
        "clas_grid.def",
        "clas_grid.blq",
        "igu00p01.erp",
        "igs14_L5copy.atx",
        "isb.tbl",
        "l2csft.tbl",
    ] {
        assert!(data.join(name).is_file(), "missing external input {name}");
    }
    let dir = std::env::temp_dir().join(format!("mrtk_claspost_full_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let template = std::fs::read_to_string(fixture_dir().join("rnx2rtkp.toml.template")).unwrap();
    let conf_text = template
        .replace("@D@", data.to_string_lossy().as_ref())
        .replace("igs14_mini.atx", "igs14_L5copy.atx");
    let conf = dir.join("rnx2rtkp.toml");
    std::fs::write(&conf, conf_text).unwrap();

    let out1 = dir.join("l6mrg_1file.nmea");
    run_post(
        &conf,
        &out1,
        &[
            data.join("0627157U.bnx"),
            data.join("0627157U.nav"),
            data.join("2025157U_ch1.l6"),
        ],
    );
    let out2 = dir.join("merge2ch.nmea");
    run_post(
        &conf,
        &out2,
        &[
            data.join("0627157U.bnx"),
            data.join("0627157U.nav"),
            data.join("2025157U_ch1.l6"),
            data.join("2025157U_ch2.l6"),
        ],
    );

    let reference = parse_gga(&data.join("ref_L6_2CH.nmea"));
    let one = parse_gga(&out1);
    let metrics = compare_nmea_metrics(&reference, &one);
    assert_eq!(metrics.missing, 0, "l6mrg_1file missing epochs");
    assert!(
        metrics.rms3d < 0.10,
        "l6mrg_1file 3D RMS {:.6}m exceeds upstream official gate",
        metrics.rms3d
    );
    assert!(
        metrics.test_fix_rate - metrics.ref_fix_rate >= -5.0,
        "l6mrg_1file fix rate degraded: ref {:.2}% test {:.2}%",
        metrics.ref_fix_rate,
        metrics.test_fix_rate
    );

    let merged = parse_gga(&out2);
    let diff = compare_nmea_metrics(&one, &merged);
    assert_eq!(diff.missing, 0, "merge output missing epochs");
    assert!(
        diff.rms3d >= 0.002,
        "merge sensitivity too small: {:.6}m",
        diff.rms3d
    );
}

#[test]
#[ignore = "full-hour external-data lane; run in release with MRTK_CLASLIB_DIR or ~/.cache/mrtk-rs-data/claslib"]
fn post_clas_ppprtk_regularly_matches_upstream() {
    let data = external_claslib_dir();
    for name in [
        "0627239Q.obs",
        "sept_2019239.nav",
        "2019239Q.l6",
        "clas_grid.def",
        "clas_grid.blq",
        "igu00p01.erp",
        "igs14_L5copy.atx",
        "isb.tbl",
        "l2csft.tbl",
    ] {
        assert!(data.join(name).is_file(), "missing external input {name}");
    }
    let dir = std::env::temp_dir().join(format!("mrtk_claspost_regularly_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let template = std::fs::read_to_string(fixture_dir().join("rnx2rtkp.toml.template")).unwrap();
    let conf_text = template
        .replace("@D@", data.to_string_lossy().as_ref())
        .replace("igs14_mini.atx", "igs14_L5copy.atx")
        .replace(
            "float_count = 15    # (epoch)",
            "float_count = 15    # (epoch)\nreset_interval = 600",
        );
    let conf = dir.join("rnx2rtkp.toml");
    std::fs::write(&conf, conf_text).unwrap();
    let out = dir.join("regularly.nmea");
    run_post_window(
        &conf,
        &out,
        &[
            data.join("0627239Q.obs"),
            data.join("sept_2019239.nav"),
            data.join("2019239Q.l6"),
        ],
        "1",
        "2019/08/27",
        "16:00:00",
        "2019/08/27",
        "16:59:59",
    );

    let rows = parse_gga(&out);
    let expected = [
        ("161002.00", 36.10363838333333, 140.086321225, 30.126, 13),
        ("162002.00", 36.10363322166667, 140.0863201, 33.408, 16),
        ("163002.00", 36.10362985, 140.086321575, 34.352, 17),
        (
            "164002.00",
            36.103634848333336,
            140.08632241333333,
            33.736,
            17,
        ),
        (
            "165002.00",
            36.103633398333336,
            140.08632347666668,
            33.944,
            17,
        ),
    ];
    for (time, lat, lon, h, ns) in expected {
        let row = rows
            .get(time)
            .unwrap_or_else(|| panic!("missing reset epoch {time}"));
        assert_eq!(row.q, 1, "reset epoch {time} must be upstream SOLQ_SINGLE");
        assert_eq!(row.ns, ns, "reset epoch {time} satellite count");
        assert_eq!(
            row.refid, "0000",
            "reset epoch {time} must not keep CLAS refid"
        );
        assert_eq!(row.age, 0.0, "reset epoch {time} age");
        assert!(
            (row.lat - lat).abs() < 1e-10
                && (row.lon - lon).abs() < 1e-10
                && (row.h - h).abs() < 0.001,
            "reset epoch {time} SPP position {:?}",
            row
        );
    }
    let singles = rows.values().filter(|r| r.q == 1).count();
    assert_eq!(
        singles,
        expected.len(),
        "only periodic-reset epochs may be single"
    );
    assert_eq!(
        rows.len(),
        3580,
        "full-hour oracle must retain the upstream output epoch count"
    );
    assert_eq!(
        rows.values().filter(|r| r.q == 4 || r.q == 5).count(),
        3575,
        "upstream regularly_check recovered-epoch count"
    );
}

#[test]
#[ignore = "ten-minute external-data lane; run in release with MRTK_CLASLIB_DIR or ~/.cache/mrtk-rs-data/claslib"]
fn post_clas_ppprtk_qzs_ar_off_stat_matches_upstream_semantics() {
    let data = external_claslib_dir();
    for name in [
        "0627239Q.obs",
        "sept_2019239.nav",
        "2019239Q.l6",
        "clas_grid.def",
        "clas_grid.blq",
        "igu00p01.erp",
        "igs14_L5copy.atx",
        "isb.tbl",
        "l2csft.tbl",
    ] {
        assert!(data.join(name).is_file(), "missing external input {name}");
    }
    let dir = std::env::temp_dir().join(format!("mrtk_claspost_qzsar_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let template = std::fs::read_to_string(fixture_dir().join("rnx2rtkp.toml.template")).unwrap();
    let conf_text = template
        .replace("@D@", data.to_string_lossy().as_ref())
        .replace("igs14_mini.atx", "igs14_L5copy.atx")
        .replace("qzs_ar = true", "qzs_ar = false");
    let conf = dir.join("rnx2rtkp.toml");
    std::fs::write(&conf, conf_text).unwrap();
    let out = dir.join("qzs_ar_off.nmea");
    run_post_window(
        &conf,
        &out,
        &[
            data.join("0627239Q.obs"),
            data.join("sept_2019239.nav"),
            data.join("2019239Q.l6"),
        ],
        "1",
        "2019/08/27",
        "16:00:00",
        "2019/08/27",
        "16:09:59",
    );

    let stat = out.with_extension("nmea.stat");
    let lines: Vec<String> = std::fs::read_to_string(&stat)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let count_tag = |tag: &str| lines.iter().filter(|l| l.starts_with(tag)).count();
    assert_eq!(count_tag("$POS,"), 580, "upstream $POS count");
    assert_eq!(count_tag("$VELACC,"), 580, "upstream $VELACC count");
    assert_eq!(count_tag("$ION,"), 7540, "upstream $ION count");
    assert_eq!(count_tag("$SAT,"), 22620, "upstream $SAT count");

    let mut valid = [0usize; 4];
    let mut fixed_or_held = 0usize;
    for line in &lines {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() > 11 && f[0] == "$SAT" && f[3].starts_with('J') && f[9] == "1" {
            let freq: usize = f[4].parse().unwrap();
            valid[freq] += 1;
            if f[11] == "2" || f[11] == "3" {
                fixed_or_held += 1;
            }
        }
    }
    assert_eq!(valid[1], 1348, "upstream QZSS valid L1 records");
    assert_eq!(valid[2], 1349, "upstream QZSS valid L2 records");
    assert_eq!(valid[3], 0, "QZSS must not use L5 in the l1+l2 lane");
    assert_eq!(fixed_or_held, 0, "qzs_ar=off must leave QZSS float");

    let rows = parse_gga(&out);
    assert_eq!(rows.len(), 580, "upstream output epoch count");
    assert_eq!(rows.values().filter(|r| r.q == 4).count(), 575);
    assert_eq!(rows.values().filter(|r| r.q == 5).count(), 5);
}

#[test]
#[ignore = "30-second external-data lane; run in release with MRTK_CLASLIB_DIR or ~/.cache/mrtk-rs-data/claslib"]
fn post_clas_ppprtk_30s_matches_upstream_oracle() {
    let data = external_claslib_dir();
    for name in [
        "0627239Q.obs",
        "sept_2019239.nav",
        "2019239Q.l6",
        "clas_grid.def",
        "clas_grid.blq",
        "igu00p01.erp",
        "igs14_L5copy.atx",
        "isb.tbl",
        "l2csft.tbl",
    ] {
        assert!(data.join(name).is_file(), "missing external input {name}");
    }
    let dir = std::env::temp_dir().join(format!("mrtk_claspost_30s_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let template = std::fs::read_to_string(fixture_dir().join("rnx2rtkp.toml.template")).unwrap();
    let conf_text = template
        .replace("@D@", data.to_string_lossy().as_ref())
        .replace("igs14_mini.atx", "igs14_L5copy.atx");
    let conf = dir.join("rnx2rtkp.toml");
    std::fs::write(&conf, conf_text).unwrap();
    let out = dir.join("clas30s.nmea");
    run_post_window(
        &conf,
        &out,
        &[
            data.join("0627239Q.obs"),
            data.join("sept_2019239.nav"),
            data.join("2019239Q.l6"),
        ],
        "30",
        "2019/08/27",
        "16:00:00",
        "2019/08/27",
        "16:59:59",
    );

    let reference = fixture_dir().join("ref_2019_30s.nmea");
    let ref_rows = parse_gga(&reference);
    let test_rows = parse_gga(&out);
    let metrics = compare_nmea_metrics(&ref_rows, &test_rows);
    assert_eq!(metrics.missing, 0, "missing upstream epochs");
    assert_eq!(ref_rows.len(), 119, "upstream oracle epoch count");
    assert_eq!(test_rows.len(), 119, "Rust output epoch count");
    for (time, rr) in &ref_rows {
        let tr = test_rows.get(time).unwrap();
        assert_eq!(tr.q, rr.q, "quality mismatch at {time}");
        assert_eq!(tr.ns, rr.ns, "satellite-count mismatch at {time}");
        assert_eq!(tr.refid, rr.refid, "reference-id mismatch at {time}");
    }
    assert_eq!(ref_rows.values().filter(|r| r.q == 4).count(), 114);
    assert_eq!(test_rows.values().filter(|r| r.q == 4).count(), 114);
    assert_eq!(ref_rows.values().filter(|r| r.q == 5).count(), 5);
    assert_eq!(test_rows.values().filter(|r| r.q == 5).count(), 5);

    let ref_gga: std::collections::BTreeMap<String, String> = std::fs::read_to_string(&reference)
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("$GNGGA"))
        .map(|l| (l.split(',').nth(1).unwrap().to_string(), l.to_string()))
        .collect();
    let test_gga: std::collections::BTreeMap<String, String> = std::fs::read_to_string(&out)
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("$GNGGA"))
        .map(|l| (l.split(',').nth(1).unwrap().to_string(), l.to_string()))
        .collect();
    let exact = ref_gga
        .iter()
        .filter(|(t, l)| test_gga.get(*t) == Some(*l))
        .count();
    assert_eq!(exact, 117, "current upstream byte-parity residual changed");
    assert!(
        metrics.rms3d <= 0.00003,
        "30s oracle 3D RMS {:.6} m exceeds the current 0.03 mm regression bound",
        metrics.rms3d
    );
}
