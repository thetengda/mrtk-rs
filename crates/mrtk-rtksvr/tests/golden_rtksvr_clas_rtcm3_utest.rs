#![allow(clippy::chunks_exact_to_as_chunks)] // fixed 8-byte RTCM3 scheduling chunks are clearer than as_chunks here
//! golden: upstream full-hour CLAS realtime matrix with an RTCM3 rover.
//!
//! This is the Rust counterpart of upstream CTest `rtkrcv_rt_clas_rtcm3` and
//! `rtkrcv_rt_clas_rtcm3_abs_check` for the 2019/08/27 session-Q hour. The
//! RTCM3 rover artifact is the upstream `make_clas_rtcm3_rover.py` product
//! compressed in `tests/data/clas239_full`; the lane decompresses it beside its
//! upstream-generated time tag and uses the official x10 replay. The matrix is
//! intentionally `#[ignore]`: run it explicitly with
//! `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_clas_rtcm3_utest -- --ignored --nocapture`.

use mrtk_core::coord::{ecef2enu, ecef2pos, pos2ecef};
use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas239_full")
}

fn work349() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work349")
}

#[derive(Debug, Clone, PartialEq)]
struct GgaRow {
    lat: f64,
    lon: f64,
    h_ell: f64,
    quality: i32,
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
            })
        })
        .collect()
}

fn count_gga_sentences(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("$GNGGA") || l.starts_with("$GPGGA"))
        .count()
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
/// 2019/08/27: element-wise median ECEF over the ±7 day window and the 68th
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
        if !((2019, 8, 20)..=(2019, 9, 3)).contains(&date) {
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

fn temp_out() -> PathBuf {
    std::env::temp_dir().join(format!(
        "mrtk-rs-clas239-rtcm3-{}-{}.nmea",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn unpack_rtcm3_fixture(dir: &Path) -> PathBuf {
    use std::io::Read;
    let src = data_dir();
    let mut compressed = Vec::new();
    std::fs::File::open(src.join("0627239Q.rtcm3.gz"))
        .unwrap()
        .read_to_end(&mut compressed)
        .unwrap();
    let mut decoder = flate2::read::GzDecoder::new(&compressed[..]);
    let mut data = Vec::new();
    decoder.read_to_end(&mut data).unwrap();
    let rover = dir.join("0627239Q.rtcm3");
    std::fs::write(&rover, data).unwrap();
    std::fs::copy(
        src.join("0627239Q.rtcm3.tag"),
        dir.join("0627239Q.rtcm3.tag"),
    )
    .unwrap();
    rover
}

fn run_full_lane(out: &Path) {
    let dir = data_dir();
    let temp = std::env::temp_dir().join(format!("mrtk-rs-rtcm3-fixture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    let rover = unpack_rtcm3_fixture(&temp);
    let template = std::fs::read_to_string(dir.join("rtkrcv_clas_full.template.toml")).unwrap();
    let rover_line = format!("{}::T::x10", rover.to_str().unwrap());
    let text = template
        .replace("{{FIXTUREFULL}}/0627239Q.bnx::T::x10", &rover_line)
        .replace("format = \"binex\"", "format = \"rtcm3\"")
        .replace("{{WORK349}}", work349().to_str().unwrap())
        .replace("{{FIXTUREFULL}}", dir.to_str().unwrap())
        .replace("{{OUT}}", out.to_str().unwrap());
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    svr.start_with_config(&cfg).unwrap();
    let target_rows = 3599usize;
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
}

fn spawn_lane_process(out: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .arg("clas_rtcm3_fullhour_lane_child")
        .arg("--exact")
        .arg("--ignored")
        .arg("--nocapture")
        .env("MRTK_CLAS239_RTCM3_OUT", out)
        .spawn()
        .unwrap()
}

/// Child process entry point. upstream runs rtkrcv in a separate process; that
/// separation matters because timeget/timeset is intentionally process-global
/// and non-reentrant. The parent matrix spawns this exact ignored test in a child process.
#[test]
#[ignore = "child-process lane entry; spawned explicitly by the ignored parent matrix"]
fn clas_rtcm3_fullhour_lane_child() {
    let Ok(out) = std::env::var("MRTK_CLAS239_RTCM3_OUT") else {
        return;
    };
    run_full_lane(Path::new(&out));
}

fn getbits(data: &[u8], pos: usize, len: usize) -> u32 {
    let mut out = 0u32;
    for j in pos..pos + len {
        out = (out << 1) | (((data[j / 8] >> (7 - (j % 8))) & 1) as u32);
    }
    out
}

fn sha256(data: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(data))
}

#[test]
fn rtcm3_fixture_matches_upstream_generation_contract() {
    use std::io::Read;
    let mut compressed = Vec::new();
    std::fs::File::open(data_dir().join("0627239Q.rtcm3.gz"))
        .unwrap()
        .read_to_end(&mut compressed)
        .unwrap();
    assert_eq!(
        sha256(&compressed),
        "840e46edcb4bd9202520367c4fef26f6760a9f7553b29dea7a5d53e334a57c77"
    );
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(&compressed[..])
        .read_to_end(&mut data)
        .unwrap();
    assert_eq!(data.len(), 2_922_917);
    assert_eq!(
        sha256(&data),
        "3f5f7431744df208f882a43fbd4ef9d841415f328c764d97d6d5d4d5c72708fc"
    );
    let mut counts = std::collections::HashMap::<u32, usize>::new();
    let mut i = 0usize;
    while i + 6 <= data.len() {
        if data[i] != 0xd3 {
            i += 1;
            continue;
        }
        let n = (((data[i + 1] & 3) as usize) << 8) | data[i + 2] as usize;
        if i + 6 + n > data.len() {
            break;
        }
        let typ = getbits(&data[i + 3..i + 3 + n], 0, 12);
        *counts.entry(typ).or_insert(0) += 1;
        i += 6 + n;
    }
    assert_eq!(i, data.len());
    assert_eq!(counts.get(&1077), Some(&3599));
    assert_eq!(counts.get(&1097), Some(&3599));
    assert_eq!(counts.get(&1117), Some(&3599));
    assert_eq!(counts.get(&1019), Some(&14));
    assert_eq!(counts.get(&1044), Some(&8));
    assert_eq!(counts.get(&1046), Some(&168));
    assert_eq!(counts.values().sum::<usize>(), 10_987);

    let tag = std::fs::read(data_dir().join("0627239Q.rtcm3.tag")).unwrap();
    assert_eq!(
        sha256(&tag),
        "170197cb835be49454706b1c54472b4b5cfa411c33d1b493fcc9f6eed212b9ae"
    );
    assert_eq!(tag.len(), 87_980);
    assert_eq!(u32::from_le_bytes(tag[60..64].try_into().unwrap()), 0);
    assert_eq!(
        u32::from_le_bytes(tag[64..68].try_into().unwrap()),
        1_566_921_620
    );
    assert_eq!(f64::from_le_bytes(tag[68..76].try_into().unwrap()), 0.0);
    let recs: Vec<(u32, u32)> = tag[76..]
        .chunks_exact(8)
        .map(|r| {
            (
                u32::from_le_bytes(r[..4].try_into().unwrap()),
                u32::from_le_bytes(r[4..].try_into().unwrap()),
            )
        })
        .collect();
    assert_eq!(recs.len(), 10_988);
    assert_eq!(
        recs.iter()
            .map(|r| r.0)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3600
    );
    assert!(recs
        .windows(2)
        .all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1));
    assert_eq!(recs.last().copied(), Some((3_599_000, 2_922_917)));
}

#[test]
fn rtksvrstart_propagates_clas_signal_plan_to_rtcm_decoder() {
    use mrtk_io::sigplan::{apply_claslib_ppprtk_obsdef, SigPlan};
    use mrtk_opt::types::PrcOpt;
    use mrtk_rcv::STRFMT_RTCM3;
    use mrtk_stream::stream::STR_NONE;

    let mut plan = SigPlan::default_layout();
    apply_claslib_ppprtk_obsdef(&mut plan);
    let mut prc = PrcOpt::default();
    prc.sigplan = plan;
    let mut svr = RtkSvr::new();
    svr.start(
        10,
        4096,
        &[STR_NONE; 8],
        &[
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
        &[STRFMT_RTCM3, 0, 0],
        0,
        1000,
        0,
        &[0.0; 3],
        &prc,
    )
    .unwrap();
    svr.stop();

    /* fidelity: upstream copies prcopt.sigplan into rtcm[i].nav.sigplan for
    every input. The Rust decoder owns the same table directly on Rtcm. CLAS
    places QZSS L2/L5 in slots 1/2 and Galileo E5a/E5b in slots 2/4; leaving
    the receiver default layout swaps those measurements. */
    assert_eq!(svr.rtcm[0].sigplan.freq_num[3][..4], [1, 2, 5, 6]);
    assert_eq!(svr.rtcm[0].sigplan.freq_num[2][..5], [1, 0, 5, 6, 7]);
    assert!(svr.rtcm[0].sigplan.qzs_l1_claslib);
}

#[test]
fn rover_time_selects_rtcm_clock_only_for_rtcm_rover() {
    use mrtk_core::time::Gtime;
    use mrtk_rcv::{STRFMT_BINEX, STRFMT_RTCM3};
    let mut svr = mrtk_rtksvr::svr::RtkSvr::new();
    svr.raw[0].time = Gtime::gpst(2068, 230400.0);
    svr.rtcm[0].time = Gtime::gpst(2068, 230459.0);
    svr.format[0] = STRFMT_RTCM3;
    assert_eq!(svr.rover_time().tow(), 230459.0);
    svr.format[0] = STRFMT_BINEX;
    assert_eq!(svr.rover_time().tow(), 230400.0);
}

#[test]
fn f5_reference_matches_upstream_official_window() {
    let (xyz, precision, days) = f5_reference(&data_dir().join("960627.19.pos"));
    let llh = ecef2pos(&xyz);
    assert_eq!(days, 15);
    assert!((xyz[0] - -3957235.3757).abs() < 1e-7);
    assert!((xyz[1] - 3310368.2073).abs() < 1e-7);
    assert!((xyz[2] - 3737529.7065).abs() < 1e-7);
    assert!((llh[0].to_degrees() - 36.1036336227).abs() < 1e-8);
    assert!((llh[1].to_degrees() - 140.0863186934).abs() < 1e-8);
    assert!(
        (precision - 0.0069424628).abs() < 1e-8,
        "F5 68th-percentile precision mismatch: rust {precision:.12} upstream 0.0069424628"
    );
}

#[test]
fn nmea_coordinate_and_height_parse_matches_gga_layout() {
    assert_eq!(nmea_to_deg("3606.2180088", "N", true), Some(36.10363348));
    assert_eq!(
        nmea_to_deg("14005.1791659", "E", false),
        Some(140.08631943166667)
    );
    assert_eq!(nmea_to_deg("3606.2180088", "S", true), Some(-36.10363348));
}

/// Full-hour official matrix. This is ignored in normal workspace runs because
/// the x10 realtime replay costs about six minutes even in release.
#[test]
#[ignore = "full-hour realtime matrix; run explicitly in release mode"]
fn clas_rtcm3_fullhour_official_matrix() {
    let out = temp_out();
    let mut child = spawn_lane_process(&out);
    let status = child.wait().unwrap();
    assert!(status.success(), "full-hour lane child failed: {status}");
    let rows = parse_gga(&out);
    eprintln!("full-hour output retained: {}", out.display());

    // fidelity: upstream run_rtkrcv_test.sh derives this from the archived
    // 3599-row reference as int(3599 * 0.90); the oracle records that count and
    // hash, so the bulky reference output itself is not duplicated in this repo.
    let reference_count = 3599usize;
    let line_threshold = reference_count * 90 / 100;
    let sentence_count = count_gga_sentences(&out);
    assert!(
        sentence_count >= line_threshold,
        "official line-count gate: epochs {sentence_count} < {line_threshold} (90% of the {reference_count}-row reference)"
    );

    let (reference, ref_precision, _) = f5_reference(&data_dir().join("960627.19.pos"));
    let abs = abs_metrics(&rows, &reference);
    eprintln!(
        "matrix summary: rows={sentence_count}; evaluated={}; abs p68={:.5}m p95={:.5}m fix={:.2}% max={:.3}m",
        abs.epochs, abs.p68_2d, abs.p95_2d, abs.fix_rate, abs.max_2d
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
        abs.p68_2d < 0.090 || abs.p68_2d < ref_prec_2d,
        "official abs 1sigma gate: {:.3}m (tol 0.090m, ref2d {:.4}m)",
        abs.p68_2d,
        ref_prec_2d
    );
    assert!(
        abs.p95_2d < 0.090 || abs.p95_2d < ref_prec_2d,
        "official abs 95% gate: {:.3}m (tol 0.090m, ref2d {:.4}m)",
        abs.p95_2d,
        ref_prec_2d
    );
}
