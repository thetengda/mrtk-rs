//! golden: upstream `rtkrcv_clas_l6gap_nomerge/merge` integration harness (#363).
//!
//! Rust counterpart of the upstream CTest lanes: 20 min of a live mosaic-G5
//! SBF capture (DOY 2026-296) with receiver block drops of 1-2 s every few
//! minutes, QZSRawL6D frames included, replayed at x10 through the single
//! rover stream (container demux) in both l6_merge settings. The official
//! gates (`check_clas_l6gap.py --llh 35.666341805,139.792211221,59.7614 --end
//! 20:24:41 --min-fix 0.95 --max-herr 1.0 --max-misfix 0 --max-gap 5`,
//! max-herr-any default 30) are behavioural accuracy gates against the antenna
//! reference, not bit-parity: upstream notes RT replay is not bit-reproducible.
//! The lanes are intentionally `#[ignore]`: run explicitly with
//! `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_l6gap_utest -- --ignored --nocapture`.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtksvr_l6gap")
}

fn work022() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work022")
}

fn fixture239() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas239_full")
}

/// antenna reference of the handover/l6gap captures (TOPCON CR-G5 no radome),
/// upstream `_HO_TRUTH_LLH`.
const REF_LLH: (f64, f64, f64) = (35.666341805, 139.792211221, 59.7614);

#[derive(Debug, Clone)]
struct GgaRow {
    utc_s: f64,
    quality: i32,
    herr: f64,
    uerr: f64,
}

/// fidelity: check_clas_l6gap.read_gga — (utc seconds-of-day, quality,
/// horizontal error m, up error m) of the GGA sentences.
fn read_gga(path: &Path) -> Vec<GgaRow> {
    let (lat0, lon0, h0) = REF_LLH;
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.trim().split(',').collect();
            if f.len() < 12 || !f[0].ends_with("GGA") || f[1].is_empty() || f[2].is_empty() {
                return None;
            }
            let tstr = f[1];
            if tstr.len() < 6 {
                return None;
            }
            let t = tstr[..2].parse::<f64>().ok()? * 3600.0
                + tstr[2..4].parse::<f64>().ok()? * 60.0
                + tstr[4..].parse::<f64>().ok()?;
            let lat_raw = f[2];
            let lat = (lat_raw[..2].parse::<f64>().ok()?
                + lat_raw[2..].parse::<f64>().ok()? / 60.0)
                * if f[3] == "N" { 1.0 } else { -1.0 };
            let lon_raw = f[4];
            let lon = (lon_raw[..3].parse::<f64>().ok()?
                + lon_raw[3..].parse::<f64>().ok()? / 60.0)
                * if f[5] == "E" { 1.0 } else { -1.0 };
            let dn = (lat - lat0).to_radians() * 6378137.0;
            let de = (lon - lon0).to_radians() * 6378137.0 * lat0.to_radians().cos();
            let quality = if f[6].is_empty() {
                0
            } else {
                f[6].parse::<i32>().ok()?
            };
            let alt = f[9].parse::<f64>().ok()?;
            let geoid = if f[11].is_empty() {
                0.0
            } else {
                f[11]
                    .split('*')
                    .next()
                    .unwrap_or("")
                    .parse::<f64>()
                    .unwrap_or(0.0)
            };
            Some(GgaRow {
                utc_s: t,
                quality,
                herr: dn.hypot(de),
                uerr: alt + geoid - h0,
            })
        })
        .collect()
}

#[derive(Debug, Default)]
struct Metrics {
    epochs: usize,
    max_herr_any: f64,
    first_fix: f64,
    max_gap: f64,
    fix_rate: f64,
    max_herr: f64,
    misfix: usize,
    median_up: f64,
    has_fix: bool,
}

/// fidelity: check_clas_l6gap.metrics — end is the last epoch of the window
/// (20:24:41 UTC = sod 74681), so a lost tail fails the gap gate.
fn metrics(rows: &[GgaRow], end: f64) -> Metrics {
    let mut m = Metrics {
        epochs: rows.len(),
        max_herr_any: rows.iter().map(|r| r.herr).fold(0.0, f64::max),
        ..Metrics::default()
    };
    let fixed: Vec<&GgaRow> = rows.iter().filter(|r| r.quality == 4).collect();
    if fixed.is_empty() {
        return m;
    }
    m.has_fix = true;
    let t0 = fixed[0].utc_s;
    let t1 = end.max(rows.last().unwrap().utc_s);
    let after: Vec<&GgaRow> = rows.iter().filter(|r| r.utc_s >= t0).collect();
    m.first_fix = t0 - rows[0].utc_s;
    let mut timeline: Vec<f64> = after.iter().map(|r| r.utc_s).collect();
    timeline.push(t1);
    m.max_gap = timeline.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
    m.fix_rate = after.iter().filter(|r| r.quality == 4).count() as f64 / ((t1 - t0).round() + 1.0);
    let precise: Vec<&&GgaRow> = after
        .iter()
        .filter(|r| r.quality == 4 || r.quality == 5)
        .collect();
    m.max_herr = precise.iter().map(|r| r.herr).fold(0.0, f64::max);
    m.misfix = after
        .iter()
        .filter(|r| r.quality == 4 && r.herr > 0.30)
        .count();
    let mut up: Vec<f64> = after
        .iter()
        .filter(|r| r.quality == 4)
        .map(|r| r.uerr)
        .collect();
    up.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if !up.is_empty() {
        m.median_up = up[up.len() / 2];
    }
    m
}

fn run_l6gap_lane(out: &Path, l6_merge: i32) {
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_clas_l6gap.template.toml")).unwrap();
    let rover = dir.join("G5P3296u_20m.sbf");
    let text = template
        .replace("{{ROVER}}", rover.to_str().unwrap())
        .replace("{{OUT}}", out.to_str().unwrap())
        .replace("{{WORK022}}", work022().to_str().unwrap())
        .replace("{{FIXTURE239}}", fixture239().to_str().unwrap())
        .replace("{{L6MERGE}}", &l6_merge.to_string());
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    svr.start_with_config(&cfg).unwrap();
    /* upstream replays at x10: 20 min of data finish in about two wall-clock
    minutes; the official run script allows 300 s. Watch for output
    stabilization. */
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
    let mut last_n = 0usize;
    let mut last_change = std::time::Instant::now();
    loop {
        let n = count_gga(out);
        if n != last_n {
            last_n = n;
            last_change = std::time::Instant::now();
        }
        if (n > 0 && last_change.elapsed() >= std::time::Duration::from_secs(15))
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    svr.stop();
}

fn count_gga(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.ends_with("GGA") || l.contains("GGA,"))
        .filter(|l| l.starts_with("$GNGGA") || l.starts_with("$GPGGA"))
        .count()
}

fn check_lane(l6_merge: i32) {
    let out = std::env::temp_dir().join(format!("rtksvr_l6gap_merge{l6_merge}_out.nmea"));
    let _ = std::fs::remove_file(&out);
    run_l6gap_lane(&out, l6_merge);
    let rows = read_gga(&out);
    assert!(!rows.is_empty(), "lane produced no GGA rows at all");
    /* 20:24:41 UTC = 20*3600+24*60+41 = 73481 s */
    let m = metrics(&rows, 73481.0);
    eprintln!(
        "l6_merge={l6_merge}: epochs {} first_fix {:.1}s fix_rate {:.4} max_herr {:.3} misfix {} max_gap {:.1} max_herr_any {:.3} median_up {:.3}",
        m.epochs, m.first_fix, m.fix_rate, m.max_herr, m.misfix, m.max_gap, m.max_herr_any, m.median_up
    );
    assert!(m.has_fix, "no fixed solution");
    assert!(
        m.max_herr_any <= 30.0,
        "horizontal error {:.1} m > 30 m (any epoch)",
        m.max_herr_any
    );
    assert!(m.fix_rate >= 0.95, "fix rate {:.4} < 0.95", m.fix_rate);
    assert!(
        m.max_herr <= 1.0,
        "Fix/Float horizontal error {:.2} m > 1.0 m",
        m.max_herr
    );
    assert_eq!(m.misfix, 0, "{} fixed epochs > 0.30 m", m.misfix);
    assert!(m.max_gap <= 5.0, "solution gap {:.1} s > 5 s", m.max_gap);

    /* informational oracle comparison (not gated — upstream states RT replay
    is not bit-reproducible): upstream merge/nomerge oracles both measured
    first_fix 5.0 s, fix_rate 0.9838, max_herr 0.0524, max_gap 2.0. The
    convergence-timing divergence is registered in ledger.md. */
    let oracle = data_dir().join(if l6_merge == 0 {
        "out_nomerge.nmea"
    } else {
        "out_merge.nmea"
    });
    let orows = read_gga(&oracle);
    if !orows.is_empty() {
        let om = metrics(&orows, 73481.0);
        eprintln!(
            "  upstream oracle: epochs {} first_fix {:.1}s fix_rate {:.4} max_herr {:.3} max_gap {:.1}",
            om.epochs, om.first_fix, om.fix_rate, om.max_herr, om.max_gap
        );
    }
}

/// fixture contract: the committed capture slice and its replay tag are
/// byte-identical copies of the upstream clas_l6gap-v1 release asset payloads
/// (size + sha256 pinning, see .provenance).
#[test]
fn l6gap_fixture_matches_upstream_release_contract() {
    use std::io::Read;
    let cases = [
        (
            "G5P3296u_20m.sbf",
            6036380usize,
            "703019f8633d4fd5179a51444205adb9304ae1ba32222dc0d8b2249c4625f8ef",
        ),
        (
            "G5P3296u_20m.sbf.tag",
            172204,
            "0bc2d841aaf8bdb122e41dabcea011fb77b9ed63e5c1ac938e46187fc12dd4da",
        ),
    ];
    for (name, size, sha) in cases {
        let mut data = Vec::new();
        std::fs::File::open(data_dir().join(name))
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(data.len(), size, "{name} size mismatch");
        let digest = sha256_hex(&data);
        assert_eq!(digest, sha, "{name} sha256 mismatch");
    }
}

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bitlen = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

#[test]
#[ignore]
fn l6gap_nomerge_lane_passes_upstream_behavioral_gates() {
    check_lane(0);
}

#[test]
#[ignore]
fn l6gap_merge_lane_passes_upstream_behavioral_gates() {
    check_lane(1);
}
