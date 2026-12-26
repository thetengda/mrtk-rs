#![allow(clippy::while_let_loop)] // frame scan keeps explicit cursor bookkeeping close to the fixture generator
//! golden: upstream `rtkrcv_rt_clas_sf1gap` realtime integration harness.
//!
//! The ignored release test reproduces the upstream fixture generation and
//! recovery gates: subframe 1 of every 300 s CLAS frame is zero-filled, the
//! replay starts its time-tag clock at +2400 s, and Fix must return within the
//! upstream 70 s window after each evaluated loss. Run explicitly with
//! `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_clas_sf1gap_utest -- --ignored --nocapture`.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const PREAMBLE: [u8; 4] = [0x1a, 0xcf, 0xfc, 0x1d];
const FRAME_LEN: usize = 250;
const SUBFRAME_FRAMES: usize = 5;
const CSSR_MSG_NUM: u32 = 4073;
const ST_MASK: u32 = 1;
const GPST_UTC: i32 = 18;
const WINDOW: usize = 70;

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas239_full")
}

fn work349() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work349")
}

fn getbits(buf: &[u8], pos: usize, n: usize) -> u32 {
    let mut v = 0u32;
    for i in pos..pos + n {
        v = (v << 1) | (((buf[i >> 3] >> (7 - (i & 7))) & 1) as u32);
    }
    v
}

/// fidelity: scripts/tests/make_clas_sf1_gap.py blank_subframe1. Zero-filled
/// frames keep the file length so the original time tags remain valid.
fn blank_subframe1(data: &mut [u8], period: i32) -> Vec<(u8, i32)> {
    let mut events = Vec::new();
    let mut pending = HashMap::<u8, usize>::new();
    let mut i = 0usize;
    loop {
        let Some(found) = data[i..]
            .windows(PREAMBLE.len())
            .position(|w| w == PREAMBLE)
            .map(|p| p + i)
        else {
            break;
        };
        i = found;
        if i + FRAME_LEN > data.len() {
            break;
        }
        let frame = data[i..i + FRAME_LEN].to_vec();
        let prn = frame[4];
        let sf_ind = frame[5] & 1;
        if sf_ind != 0
            && getbits(&frame, 49, 12) == CSSR_MSG_NUM
            && getbits(&frame, 61, 4) == ST_MASK
        {
            let tow = getbits(&frame, 65, 20) as i32;
            if tow % period == 0 {
                pending.insert(prn, SUBFRAME_FRAMES);
                events.push((prn, tow));
            }
        }
        if pending.get(&prn).copied().unwrap_or(0) > 0 {
            data[i..i + FRAME_LEN].fill(0);
            *pending.get_mut(&prn).unwrap() -= 1;
        }
        i += FRAME_LEN;
    }
    events
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mrtk-rs-clas-sf1gap-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_sf1gap_fixture(dir: &Path) -> (PathBuf, Vec<(u8, i32)>) {
    let src = data_dir().join("2019239Q.l6");
    let mut data = std::fs::read(&src).unwrap();
    let events = blank_subframe1(&mut data, 300);
    let out = dir.join("2019239Q_sf1gap.l6");
    std::fs::write(&out, data).unwrap();
    std::fs::copy(
        src.with_extension("l6.tag"),
        dir.join("2019239Q_sf1gap.l6.tag"),
    )
    .unwrap();
    (out, events)
}

fn count_gga_sentences(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("$GNGGA") || l.starts_with("$GPGGA"))
        .count()
}

fn load_gga(path: &Path) -> HashMap<i32, char> {
    let mut q = HashMap::new();
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        if !line.starts_with("$GPGGA") && !line.starts_with("$GNGGA") {
            continue;
        }
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 7 || f[1].is_empty() || f[6].is_empty() {
            continue;
        }
        let hms = f[1];
        if hms.len() < 6 {
            continue;
        }
        let Ok(h) = hms[..2].parse::<i32>() else {
            continue;
        };
        let Ok(m) = hms[2..4].parse::<i32>() else {
            continue;
        };
        let Ok(sec) = hms[4..].parse::<f64>() else {
            continue;
        };
        let sod = h * 3600 + m * 60 + sec as i32;
        q.insert(
            (sod + GPST_UTC).rem_euclid(86400),
            f[6].chars().next().unwrap(),
        );
    }
    q
}

struct GapEvent {
    tow: i32,
    single_missing: usize,
    refix: bool,
}

/// fidelity: scripts/tests/check_clas_sf1_gap.py. Seconds without output are
/// counted as Single, and a loss is evaluated only when the preceding epoch
/// was Fixed.
fn evaluate_sf1gap(path: &Path, period: i32) -> (Vec<GapEvent>, usize) {
    let q = load_gga(path);
    if q.is_empty() {
        return (Vec::new(), 0);
    }
    let first = *q.keys().min().unwrap();
    let last = *q.keys().max().unwrap();
    let mut events = Vec::new();
    let mut t = (first.div_euclid(period) + 1) * period;
    while t < last - WINDOW as i32 {
        if q.get(&(t - 1)) == Some(&'4') {
            let win: Vec<char> = (0..=WINDOW as i32)
                .map(|k| q.get(&(t + k)).copied().unwrap_or('-'))
                .collect();
            let single_missing = win.iter().filter(|&&c| c == '1' || c == '-').count();
            let refix = win[31..].contains(&'4');
            events.push(GapEvent {
                tow: t,
                single_missing,
                refix,
            });
        }
        t += period;
    }
    (events, q.len())
}

fn run_sf1gap_lane(out: &Path) {
    let fixture_dir = temp_dir("fixture");
    let (l6gap, events) = make_sf1gap_fixture(&fixture_dir);
    assert_eq!(events.len(), 12, "upstream fixture must blank 12 subframes");
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_clas_full.template.toml")).unwrap();
    let rover = format!("{}/0627239Q.bnx::T::+2400::x10", dir.to_string_lossy());
    let correction = format!("{}::T::+2400::x10", l6gap.to_string_lossy());
    let text = template
        .replace("{{WORK349}}", work349().to_string_lossy().as_ref())
        .replace("{{FIXTUREFULL}}/0627239Q.bnx::T::x10", &rover)
        .replace("{{FIXTUREFULL}}/2019239Q.l6::T::x10", &correction)
        .replace("{{FIXTUREFULL}}", dir.to_string_lossy().as_ref())
        .replace("{{OUT}}", out.to_string_lossy().as_ref());
    assert!(
        text.contains("::T::+2400::x10"),
        "sf1gap config must use the upstream +2400 time-tag start"
    );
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
            || (n >= 2700 && last_change.elapsed() >= std::time::Duration::from_secs(15))
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    svr.stop();
}

fn temp_out() -> PathBuf {
    std::env::temp_dir().join(format!(
        "mrtk-rs-clas239-sf1gap-{}-{}.nmea",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn spawn_lane_process(out: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .arg("clas239_sf1gap_lane_child")
        .arg("--exact")
        .arg("--ignored")
        .arg("--nocapture")
        .env("MRTK_CLAS239_SF1GAP_OUT", out)
        .spawn()
        .unwrap()
}

#[test]
#[ignore = "child-process lane entry; spawned explicitly by the ignored parent matrix"]
fn clas239_sf1gap_lane_child() {
    let Ok(out) = std::env::var("MRTK_CLAS239_SF1GAP_OUT") else {
        return;
    };
    run_sf1gap_lane(Path::new(&out));
}

#[test]
fn blank_subframe1_matches_upstream_event_schedule() {
    let src = data_dir().join("2019239Q.l6");
    let original = std::fs::read(&src).unwrap();
    let mut data = original.clone();
    let events = blank_subframe1(&mut data, 300);
    let tows: Vec<i32> = events.iter().map(|&(_, tow)| tow).collect();
    assert_eq!(events.len(), 12);
    assert!(events.iter().all(|&(prn, _)| prn == 193));
    assert_eq!(tows, (0..12).map(|i| 230400 + i * 300).collect::<Vec<_>>());
    assert_eq!(data.len(), original.len());
    let blank_len = SUBFRAME_FRAMES * FRAME_LEN;
    for event in 0..12usize {
        let start = event * 300 * FRAME_LEN;
        assert!(
            data[start..start + blank_len].iter().all(|b| *b == 0),
            "event {event} must zero exactly five consecutive frames"
        );
    }
    let blanked = |pos: usize| {
        (0..12usize).any(|event| {
            let start = event * 300 * FRAME_LEN;
            (start..start + blank_len).contains(&pos)
        })
    };
    assert!(
        data.iter()
            .zip(original.iter())
            .enumerate()
            .all(|(pos, (a, b))| blanked(pos) || a == b),
        "bytes outside the blanked subframes must be unchanged"
    );
}

#[test]
fn sf1gap_evaluator_counts_missing_epochs_as_single() {
    let dir = temp_dir("eval");
    let path = dir.join("tiny.nmea");
    let mut rows = Vec::new();
    for gpst in 57599..57672 {
        let utc = gpst - GPST_UTC;
        let quality = if gpst == 57600 { '1' } else { '4' };
        rows.push(format!(
            "$GNGGA,{:02}{:02}{:02}.00,3600.0,N,14000.0,E,{quality},10,1.0,0.0,M,0.0,M,,*00",
            utc.div_euclid(3600).rem_euclid(24),
            utc.div_euclid(60).rem_euclid(60),
            utc.rem_euclid(60)
        ));
    }
    std::fs::write(&path, rows.join("\n")).unwrap();
    let (events, epochs) = evaluate_sf1gap(&path, 300);
    assert_eq!(epochs, 73);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].tow, 57600);
    assert_eq!(events[0].single_missing, 1);
    assert!(events[0].refix);
}

/// Full-hour upstream integration matrix lane. Ignored in normal workspace
/// runs because the x10 realtime replay costs a little over two minutes in release.
#[test]
#[ignore = "full-hour realtime matrix; run explicitly in release mode"]
fn clas239_sf1gap_official_matrix() {
    let out = temp_out();
    let mut child = spawn_lane_process(&out);
    let status = child.wait().unwrap();
    assert!(status.success(), "sf1gap lane child failed: {status}");
    let rows = count_gga_sentences(&out);
    eprintln!("sf1gap output retained: {}", out.display());

    // fidelity: upstream rtkrcv_rt_clas_sf1gap passes numeric reference 3000
    // to run_rtkrcv_test.sh, whose official gate is 90% of that count.
    assert!(
        rows >= 2700,
        "official line-count gate: epochs {rows} < 2700 (90% of reference 3000)"
    );

    let (events, epochs) = evaluate_sf1gap(&out, 300);
    let max_single = events.iter().map(|e| e.single_missing).max().unwrap_or(0);
    let failed = events
        .iter()
        .filter(|e| e.single_missing > 8 || !e.refix)
        .count();
    eprintln!(
        "sf1gap summary: rows={rows}; quality-keyed epochs={epochs}; events={} failed={failed} max-single-missing={max_single}",
        events.len()
    );
    for event in &events {
        eprintln!(
            "T={:5} single+missing={:2} refix={}",
            event.tow,
            event.single_missing,
            if event.refix { "yes" } else { "no" }
        );
    }
    assert!(events.len() >= 2, "need at least two evaluated gap events");
    assert_eq!(failed, 0, "upstream sf1gap recovery gate failed");
}
