//! golden: upstream full-hour dual-channel CLAS realtime matrix substrate.
//!
//! This is the Rust counterpart of upstream CTest `rtkrcv_rt_clas_2ch`,
//! `rtkrcv_rt_clas_2ch_merge`, `rtkrcv_rt_clas_2ch_merge_nsat_check`, and
//! `rtkrcv_rt_clas_2ch_merge_abs_check`. It uses the full 2025/06/06 hour at
//! the official x10 time-tag pacing, not the clipped 120 s smoke fixture.
//! The matrix is intentionally `#[ignore]`: run it explicitly with
//! `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_clas2ch_full_utest -- --ignored --nocapture`.

use mrtk_core::coord::{ecef2enu, ecef2pos, pos2ecef};
use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas2ch_full")
}

fn work157() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work157")
}

#[derive(Debug, Clone, PartialEq)]
struct GgaRow {
    lat: f64,
    lon: f64,
    h_ell: f64,
    quality: i32,
    nsat: i32,
}

fn nmea_to_deg(value: &str, hemi: &str, latitude: bool) -> Option<f64> {
    let deg_digits = if latitude { 2 } else { 3 };
    if value.len() <= deg_digits {
        return None;
    }
    let deg = value[..deg_digits].parse::<f64>().ok()?;
    let min = value[deg_digits..].parse::<f64>().ok()?;
    let mut out = deg + min / 60.0;
    if hemi == "S" || hemi == "W" {
        out = -out;
    }
    Some(out)
}

/// fidelity: compare_pos_abs.parse_nmea — quality-zero rows are skipped;
/// ellipsoidal height is GGA field 9 plus field 11.
fn parse_gga(path: &Path) -> Vec<GgaRow> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|raw| {
            let line = raw.trim().split('*').next().unwrap_or("");
            let f: Vec<&str> = line.split(',').collect();
            if f.len() < 10 || (f[0] != "$GPGGA" && f[0] != "$GNGGA") {
                return None;
            }
            let quality = f[6].parse::<i32>().ok()?;
            if quality == 0 || f[2].is_empty() || f[4].is_empty() {
                return None;
            }
            let lat = nmea_to_deg(f[2], f[3], true)?;
            let lon = nmea_to_deg(f[4], f[5], false)?;
            let nsat = f[7].parse::<i32>().unwrap_or(0);
            let alt_msl = f[9].parse::<f64>().ok()?;
            let geoid = f
                .get(11)
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            Some(GgaRow {
                lat,
                lon,
                h_ell: alt_msl + geoid,
                quality,
                nsat,
            })
        })
        .collect()
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) * 0.5
    }
}

/// NumPy-compatible linear-interpolation percentile for a finite sample.
fn percentile(values: &[f64], q: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.len() == 1 {
        return v[0];
    }
    let pos = q / 100.0 * (v.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        v[lo]
    } else {
        v[lo] + (v[hi] - v[lo]) * (pos - lo as f64)
    }
}

/// fidelity: compare_pos_abs.parse_f5 for the fixed official evaluation date
/// 2025/06/06: element-wise median ECEF over the ±7 day window and the 68th
/// percentile of daily 3D scatter as reference precision.
fn f5_reference(path: &Path) -> ([f64; 3], f64, usize) {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut zs = Vec::new();
    let mut in_data = false;
    for raw in std::fs::read_to_string(path).unwrap().lines() {
        let line = raw.trim();
        if line.starts_with("+DATA") {
            in_data = true;
            continue;
        }
        if line.starts_with("-DATA") {
            break;
        }
        if !in_data || line.starts_with('*') || line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() < 7 {
            continue;
        }
        let date = (
            p[0].parse::<i32>().unwrap_or(0),
            p[1].parse::<i32>().unwrap_or(0),
            p[2].parse::<i32>().unwrap_or(0),
        );
        if !((2025, 5, 30)..=(2025, 6, 13)).contains(&date) {
            continue;
        }
        xs.push(p[4].parse::<f64>().unwrap());
        ys.push(p[5].parse::<f64>().unwrap());
        zs.push(p[6].parse::<f64>().unwrap());
    }
    assert!(xs.len() >= 7, "GSI F5 ±7-day window has too few days");
    let n_days = xs.len();
    let mx = median(&mut xs.clone());
    let my = median(&mut ys.clone());
    let mz = median(&mut zs.clone());
    let reference = [mx, my, mz];
    let llh = ecef2pos(&reference);
    let scatter: Vec<f64> = xs
        .iter()
        .zip(ys.iter())
        .zip(zs.iter())
        .map(|((x, y), z)| {
            let d = [x - mx, y - my, z - mz];
            let enu = ecef2enu(&llh, &d);
            (enu[0] * enu[0] + enu[1] * enu[1] + enu[2] * enu[2]).sqrt()
        })
        .collect();
    (reference, percentile(&scatter, 68.0), n_days)
}

#[derive(Debug)]
struct AbsMetrics {
    epochs: usize,
    p68_2d: f64,
    p95_2d: f64,
    max_2d: f64,
    fix_rate: f64,
}

fn abs_metrics(rows: &[GgaRow], reference: &[f64; 3]) -> AbsMetrics {
    let ref_llh = ecef2pos(reference);
    let mut horiz = Vec::new();
    let mut fixed = 0usize;
    for row in rows {
        let xyz = pos2ecef(&[row.lat.to_radians(), row.lon.to_radians(), row.h_ell]);
        let d = [
            xyz[0] - reference[0],
            xyz[1] - reference[1],
            xyz[2] - reference[2],
        ];
        let enu = ecef2enu(&ref_llh, &d);
        horiz.push((enu[0] * enu[0] + enu[1] * enu[1]).sqrt());
        if row.quality == 4 {
            fixed += 1;
        }
    }
    AbsMetrics {
        epochs: rows.len(),
        p68_2d: percentile(&horiz, 68.0),
        p95_2d: percentile(&horiz, 95.0),
        max_2d: horiz.iter().copied().fold(0.0, f64::max),
        fix_rate: fixed as f64 / rows.len().max(1) as f64 * 100.0,
    }
}

fn count_gga_sentences(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("$GNGGA") || l.starts_with("$GPGGA"))
        .count()
}

fn fixed_mean_nsat(rows: &[GgaRow]) -> (usize, f64) {
    let ns: Vec<i32> = rows
        .iter()
        .filter(|r| r.quality == 4)
        .map(|r| r.nsat)
        .collect();
    let mean = if ns.is_empty() {
        0.0
    } else {
        ns.iter().sum::<i32>() as f64 / ns.len() as f64
    };
    (ns.len(), mean)
}

fn temp_out(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "mrtk-rs-clas2ch-full-{}-{}-{}.nmea",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn run_full_lane(merge: bool, out: &Path) -> Vec<GgaRow> {
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_2ch_full.template.toml")).unwrap();
    let mut text = template
        .replace("{{WORK157}}", work157().to_str().unwrap())
        .replace("{{FIXTUREFULL}}", dir.to_str().unwrap())
        .replace("{{OUT}}", out.to_str().unwrap());
    if !merge {
        text = text.replace("l6_merge = 1", "l6_merge = 0");
    }
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    svr.start_with_config(&cfg).unwrap();
    let target_rows = 3600usize;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(620);
    let mut last_n = 0usize;
    let mut last_change = std::time::Instant::now();
    loop {
        let n = count_gga_sentences(out);
        if n != last_n {
            last_n = n;
            last_change = std::time::Instant::now();
        }
        if n >= target_rows
            || (n >= 3000 && last_change.elapsed() >= std::time::Duration::from_secs(15))
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    svr.stop();
    parse_gga(out)
}

fn spawn_lane_process(merge: bool, out: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .arg("clas2ch_fullhour_lane_child")
        .arg("--exact")
        .arg("--ignored")
        .arg("--nocapture")
        .env("MRTK_CLAS2CH_FULL_MERGE", if merge { "1" } else { "0" })
        .env("MRTK_CLAS2CH_FULL_OUT", out)
        .spawn()
        .unwrap()
}

/// Child process entry point. upstream runs each rtkrcv lane in a separate
/// process; that separation matters because timeget/timeset is intentionally
/// process-global and non-reentrant. In normal workspace runs the environment
/// variables select the child output lane.
#[test]
#[ignore = "child-process lane entry; spawned explicitly by the ignored parent matrix"]
fn clas2ch_fullhour_lane_child() {
    let Ok(merge) = std::env::var("MRTK_CLAS2CH_FULL_MERGE") else {
        return;
    };
    let out = std::env::var("MRTK_CLAS2CH_FULL_OUT").unwrap();
    run_full_lane(merge == "1", Path::new(&out));
}

#[test]
fn f5_reference_matches_upstream_official_window() {
    let (xyz, precision, days) = f5_reference(&data_dir().join("960627.25.pos"));
    let llh = ecef2pos(&xyz);
    assert_eq!(days, 15);
    assert!((xyz[0] - -3957235.4706).abs() < 1e-7);
    assert!((xyz[1] - 3310368.1912).abs() < 1e-7);
    assert!((xyz[2] - 3737529.7036).abs() < 1e-7);
    assert!((llh[0].to_degrees() - 36.1036332699).abs() < 1e-8);
    assert!((llh[1].to_degrees() - 140.0863195068).abs() < 1e-8);
    assert!(
        (precision - 0.0071246298).abs() < 1e-8,
        "F5 68th-percentile precision mismatch: rust {precision:.12} upstream 0.0071246298"
    );
}

#[test]
fn nmea_coordinate_and_height_parse_matches_gga_layout() {
    assert_eq!(nmea_to_deg("3606.2179095", "N", true), Some(36.103631825));
    assert_eq!(nmea_to_deg("14005.1790806", "E", false), Some(140.08631801));
    assert_eq!(nmea_to_deg("3606.2179095", "S", true), Some(-36.103631825));
}

/// Full-hour official matrix. This is ignored in normal workspace runs because
/// two x10 realtime lanes cost about six minutes in parallel even in release.
#[test]
#[ignore = "full-hour realtime matrix; run explicitly in release mode"]
fn clas2ch_fullhour_official_matrix() {
    let single_out = temp_out("single");
    let merge_out = temp_out("merge");
    let mut single_child = spawn_lane_process(false, &single_out);
    let mut merge_child = spawn_lane_process(true, &merge_out);
    let single_status = single_child.wait().unwrap();
    let merge_status = merge_child.wait().unwrap();
    assert!(
        single_status.success() && merge_status.success(),
        "full-hour lane child failed: single={single_status} merge={merge_status}"
    );
    let single = parse_gga(&single_out);
    let merge = parse_gga(&merge_out);
    eprintln!("single-channel output retained: {}", single_out.display());
    eprintln!("merge output retained: {}", merge_out.display());

    let single_sentence_count = count_gga_sentences(&single_out);
    let merge_sentence_count = count_gga_sentences(&merge_out);
    assert!(
        single_sentence_count >= 3240,
        "official line-count gate: single-channel epochs {} < 3240 (90% of the 3600-row reference)",
        single_sentence_count
    );
    assert!(
        merge_sentence_count >= 3240,
        "official line-count gate: merge epochs {} < 3240 (90% of the 3600-row reference)",
        merge_sentence_count
    );

    let (single_fixed, single_mean) = fixed_mean_nsat(&single);
    let (merge_fixed, merge_mean) = fixed_mean_nsat(&merge);
    assert!(
        single_fixed >= 1000 && merge_fixed >= 1000,
        "official nsat matrix requires at least 1000 fixed epochs per lane: single={single_fixed} merge={merge_fixed}"
    );
    assert!(
        merge_mean - single_mean >= 0.5,
        "official nsat sensitivity gate: single={single_mean:.3} merge={merge_mean:.3} delta={:+.3}",
        merge_mean - single_mean
    );

    let (reference, ref_precision, _) = f5_reference(&data_dir().join("960627.25.pos"));
    let abs = abs_metrics(&merge, &reference);
    eprintln!(
        "matrix summary: rows single={single_sentence_count} merge={merge_sentence_count}; fixed single={single_fixed} merge={merge_fixed}; mean-nsat single={single_mean:.6} merge={merge_mean:.6} delta={:+.6}; abs p68={:.5}m p95={:.5}m fix={:.2}% max={:.3}m",
        merge_mean - single_mean,
        abs.p68_2d,
        abs.p95_2d,
        abs.fix_rate,
        abs.max_2d
    );
    let ref_prec_2d = ref_precision * (2.0f64 / 3.0).sqrt();
    assert!(
        abs.epochs >= 3240,
        "official abs epochs gate: {} < 3240",
        abs.epochs
    );
    assert!(
        abs.fix_rate >= 90.0,
        "official abs fix-rate gate: {:.2}% < 90%",
        abs.fix_rate
    );
    assert!(
        abs.max_2d <= 30.0,
        "official abs max-error gate: {:.3}m > 30m",
        abs.max_2d
    );
    assert!(
        abs.p68_2d < 0.120 || abs.p68_2d < ref_prec_2d,
        "official abs 1sigma gate: {:.3}m (tol 0.120m, ref2d {:.4}m)",
        abs.p68_2d,
        ref_prec_2d
    );
    assert!(
        abs.p95_2d < 0.120 || abs.p95_2d < ref_prec_2d,
        "official abs 95% gate: {:.3}m (tol 0.120m, ref2d {:.4}m)",
        abs.p95_2d,
        ref_prec_2d
    );
}
