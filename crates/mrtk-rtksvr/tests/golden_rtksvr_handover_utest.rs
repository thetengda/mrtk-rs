//! golden: upstream `rtkrcv_handover_*` integration harness (#372).
//!
//! Rust counterpart of the six upstream CTest lanes: five 15-min windows
//! around CLAS L6 satellite handovers (DOY 2026-286) replayed at x10 — the
//! D9C cases with a mosaic-G5 SBF rover plus a NEO-D9C UBX correction stream
//! (2ch, l6_merge=1), the mosaic-CLAS cases with a single SBF stream carrying
//! observations and L6 (l6_merge=0, plus mcla_e with l6_merge=1). The official
//! gates (`check_handover.py`) are behavioural: freeze/recovery/fix-rate/
//! satellite-count/position-error, because upstream states RT replay is not
//! bit-reproducible. The lanes are intentionally `#[ignore]`: run explicitly
//! with `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_handover_utest -- --ignored --nocapture`.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;

#[path = "sat_usage_helper/mod.rs"]
mod sat_usage_helper;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtksvr_handover")
}

fn work022() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work022")
}

fn fixture239() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas239_full")
}

/// antenna reference of the captures (TOPCON CR-G5 no radome), upstream
/// `_HO_TRUTH_LLH`.
const REF_LLH: (f64, f64) = (35.666341805, 139.792211221);

/// GPST - UTC in 2026, check_handover.py LEAP_S.
const LEAP_S: f64 = 18.0;

struct CaseSpec {
    name: &'static str,
    manifest_case: &'static str,
    rover: &'static str,
    corr: Option<&'static str>,
    l6_merge: i32,
    recover: f64,
    max_nonfix: usize,
    min_nsat: f64,
}

const CASES: &[CaseSpec] = &[
    CaseSpec {
        name: "d9c_m",
        manifest_case: "d9c_m",
        rover: "G5P3286m_15m.sbf",
        corr: Some("D9C1286m_15m.ubx"),
        l6_merge: 1,
        recover: 30.0,
        max_nonfix: 10,
        min_nsat: 12.0,
    },
    CaseSpec {
        name: "d9c_s",
        manifest_case: "d9c_s",
        rover: "G5P3286s_15m.sbf",
        corr: Some("D9C1286s_15m.ubx"),
        l6_merge: 1,
        recover: 30.0,
        max_nonfix: 10,
        min_nsat: 13.0,
    },
    CaseSpec {
        name: "mcla_a",
        manifest_case: "mcla_a",
        rover: "MCLA286a_15m.sbf",
        corr: None,
        l6_merge: 0,
        recover: 165.0,
        max_nonfix: 30,
        min_nsat: 12.0,
    },
    CaseSpec {
        name: "mcla_e",
        manifest_case: "mcla_e",
        rover: "MCLA286e_15m.sbf",
        corr: None,
        l6_merge: 0,
        recover: 30.0,
        max_nonfix: 10,
        min_nsat: 11.0,
    },
    CaseSpec {
        name: "mcla_o",
        manifest_case: "mcla_o",
        rover: "MCLA286o_15m.sbf",
        corr: None,
        l6_merge: 0,
        recover: 30.0,
        max_nonfix: 10,
        min_nsat: 10.0,
    },
    CaseSpec {
        name: "mcla_e_merge",
        manifest_case: "mcla_e",
        rover: "MCLA286e_15m.sbf",
        corr: None,
        l6_merge: 1,
        recover: 30.0,
        max_nonfix: 10,
        min_nsat: 11.0,
    },
];

/// (window start/end tow s, measured handover tow s) of one manifest case.
/// Extracted from the committed handover_manifest.json so the harness is
/// driven by the same artifact as upstream.
fn manifest_window(case: &str) -> (f64, f64, f64) {
    let text = std::fs::read_to_string(data_dir().join("handover_manifest.json")).unwrap();
    /* the cases array is uniform: find the case object, then the keys inside
    it. Measured against the shipped file — a malformed fixture fails loudly. */
    let needle = format!("\"case\": \"{case}\"");
    let start_idx = text
        .find(&needle)
        .unwrap_or_else(|| panic!("case {case} not in manifest"));
    let rest = &text[start_idx..];
    let ho_key = "\"measured_handover_tow_ms\": ";
    let ho_idx = rest.find(ho_key).expect("handover key");
    let ho_str = rest[ho_idx + ho_key.len()..]
        .split(|c: char| c == ',' || c == '\n' || c == '}')
        .next()
        .unwrap()
        .trim()
        .to_string();
    let win_key = "\"window_tow_ms\": [";
    let win_idx = rest.find(win_key).expect("window key");
    let win_body = &rest[win_idx + win_key.len()..];
    let end_idx = win_body.find(']').unwrap();
    let nums: Vec<f64> = win_body[..end_idx]
        .split(',')
        .map(|s| s.trim().parse::<f64>().unwrap() / 1000.0)
        .collect();
    (nums[0], nums[1], ho_str.parse::<f64>().unwrap() / 1000.0)
}

#[derive(Debug, Clone, Copy)]
struct GgaRow {
    tow_s: f64,
    quality: i32,
    nsat: i32,
}

/// fidelity: check_handover.read_gga — (gpst timeline s, quality, nsat) of
/// the GGA sentences; day = GPS day-of-week of the window start.
fn read_gga(path: &Path, day: f64) -> Vec<GgaRow> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.trim().split(',').collect();
            if f.len() < 8 || !f[0].ends_with("GGA") || f[1].is_empty() {
                return None;
            }
            let ts = f[1];
            if ts.len() < 6 {
                return None;
            }
            let h = ts[..2].parse::<f64>().ok()?;
            let m = ts[2..4].parse::<f64>().ok()?;
            let s = ts[4..].parse::<f64>().ok()?;
            Some(GgaRow {
                tow_s: day * 86400.0 + h * 3600.0 + m * 60.0 + s + LEAP_S,
                quality: if f[6].is_empty() {
                    0
                } else {
                    f[6].parse::<i32>().ok()?
                },
                nsat: if f[7].is_empty() {
                    0
                } else {
                    f[7].parse::<i32>().ok()?
                },
            })
        })
        .collect()
}

/// fidelity: check_handover.max_herr — largest horizontal error of the GGA
/// sentences against the reference.
fn max_herr(path: &Path) -> f64 {
    let (lat0, lon0) = REF_LLH;
    let mut worst = 0.0f64;
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        let f: Vec<&str> = line.trim().split(',').collect();
        if f.len() < 8 || !f[0].ends_with("GGA") || f[2].is_empty() || f[4].is_empty() {
            continue;
        }
        let lat = (f[2][..2].parse::<f64>().unwrap_or(0.0)
            + f[2][2..].parse::<f64>().unwrap_or(0.0) / 60.0)
            * if f[3] == "N" { 1.0 } else { -1.0 };
        let lon = (f[4][..3].parse::<f64>().unwrap_or(0.0)
            + f[4][3..].parse::<f64>().unwrap_or(0.0) / 60.0)
            * if f[5] == "E" { 1.0 } else { -1.0 };
        let dn = (lat - lat0).to_radians() * 6378137.0;
        let de = (lon - lon0).to_radians() * 6378137.0 * lat0.to_radians().cos();
        worst = worst.max(dn.hypot(de));
    }
    worst
}

#[derive(Debug, Default)]
struct Metrics {
    epochs: usize,
    first: f64,
    last: f64,
    max_gap: f64,
    pre_fix_rate: f64,
    nonfix_epochs: usize,
    recovery: f64,
    nsat_after: f64,
    max_herr: f64,
}

/// fidelity: check_handover.metrics — epochs on the 1 Hz timeline of the
/// window; an epoch without a solution counts as not fixed.
fn metrics(rows: &[GgaRow], start: f64, end: f64, ho: f64, pre: f64) -> Metrics {
    let mut m = Metrics {
        epochs: rows.len(),
        ..Metrics::default()
    };
    if rows.is_empty() {
        return m;
    }
    let t: Vec<f64> = rows.iter().map(|r| r.tow_s).collect();
    m.first = t[0] - start;
    m.last = t[t.len() - 1] - end;
    let mut gaps: Vec<f64> = t.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.push(end - 1.0 - t[t.len() - 1]);
    m.max_gap = gaps.into_iter().fold(0.0, f64::max);
    /* solution lookup on the rounded 1 Hz grid */
    let mut sol = std::collections::HashMap::new();
    for r in rows {
        sol.insert(r.tow_s.round() as i64, (r.quality, r.nsat));
    }
    let line: Vec<(i64, i32, i32)> = (start.ceil() as i64..end.ceil() as i64)
        .map(|s| {
            let (q, n) = sol.get(&s).copied().unwrap_or((0, 0));
            (s, q, n)
        })
        .collect();
    let before: Vec<i32> = line
        .iter()
        .filter(|(s, _, _)| (*s as f64) >= ho - pre && (*s as f64) < ho)
        .map(|(_, q, _)| *q)
        .collect();
    if !before.is_empty() {
        m.pre_fix_rate = before.iter().filter(|&&q| q == 4).count() as f64 / before.len() as f64;
    }
    let after: Vec<&(i64, i32, i32)> = line.iter().filter(|(s, _, _)| (*s as f64) >= ho).collect();
    let nonfix: Vec<i64> = after
        .iter()
        .filter(|(_, q, _)| *q != 4)
        .map(|(s, _, _)| *s)
        .collect();
    m.nonfix_epochs = nonfix.len();
    m.recovery = if let Some(&last_nf) = nonfix.last() {
        last_nf as f64 + 1.0 - ho
    } else {
        0.0
    };
    let mut nsat: Vec<i32> = after
        .iter()
        .filter(|(_, q, _)| *q == 4)
        .map(|(_, _, n)| *n)
        .collect();
    if !nsat.is_empty() {
        nsat.sort();
        m.nsat_after = if nsat.len() % 2 == 1 {
            nsat[nsat.len() / 2] as f64
        } else {
            /* statistics.median of an even-count sample averages the middle
            two — matches the python checker */
            (nsat[nsat.len() / 2 - 1] + nsat[nsat.len() / 2]) as f64 / 2.0
        };
    }
    m
}

fn run_case(spec: &CaseSpec, out: &Path, stat: Option<&Path>) {
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_handover.template.toml")).unwrap();
    let rover = dir.join(spec.rover);
    let (ctype, cpath, cfmt) = match spec.corr {
        Some(c) => (
            "file",
            format!("{}::T::x10", dir.join(c).to_str().unwrap()),
            "ubx",
        ),
        None => ("off", String::new(), ""),
    };
    let text = template
        .replace("{{ROVER}}", rover.to_str().unwrap())
        .replace("{{OUT}}", out.to_str().unwrap())
        .replace("{{WORK022}}", work022().to_str().unwrap())
        .replace("{{FIXTURE239}}", fixture239().to_str().unwrap())
        .replace("{{L6MERGE}}", &spec.l6_merge.to_string())
        .replace("{{CORRTYPE}}", ctype)
        .replace("{{CORRPATH}}", &cpath)
        .replace("{{CORRFMT}}", cfmt);
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    if let Some(stat) = stat {
        let _ = std::fs::remove_file(stat);
        assert!(
            svr.open_solution_stat(stat.to_str().unwrap(), 2),
            "upstream rtkrcv -r 2 detailed-status lane opens before rtksvrstart"
        );
    }
    svr.start_with_config(&cfg).unwrap();
    /* upstream replays at x10: 15 min of data finish in about 90 wall-clock
    seconds; the official run script allows 300 s. */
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
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    svr.stop();
    if stat.is_some() {
        svr.close_solution_stat();
    }
}

fn count_gga(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("$GNGGA") || l.starts_with("$GPGGA"))
        .count()
}

fn check_case(spec: &CaseSpec) {
    let out = std::env::temp_dir().join(format!("rtksvr_ho_{}_out.nmea", spec.name));
    let stat = std::env::temp_dir().join(format!("rtksvr_ho_{}_out.stat", spec.name));
    let _ = std::fs::remove_file(&out);
    run_case(spec, &out, Some(&stat));
    let (start, end, ho) = manifest_window(spec.manifest_case);
    let day = (start / 86400.0).floor();
    let rows = read_gga(&out, day);
    assert!(!rows.is_empty(), "{} produced no GGA rows", spec.name);
    let mut m = metrics(&rows, start, end, ho, 120.0);
    m.max_herr = max_herr(&out);
    eprintln!(
        "{}: epochs {} first {:.1} last {:.1} max_gap {:.1} pre_fix_rate {:.3} recovery {:.1} nonfix {} nsat_after {:.1} max_herr {:.2}",
        spec.name, m.epochs, m.first, m.last, m.max_gap, m.pre_fix_rate, m.recovery, m.nonfix_epochs, m.nsat_after, m.max_herr
    );
    let mut fails = Vec::new();
    if m.max_herr > 30.0 {
        fails.push(format!(
            "horizontal error {:.1} m > 30 m (any epoch)",
            m.max_herr
        ));
    }
    if m.first > 60.0 {
        fails.push(format!(
            "first solution {:.1} s after window start > 60 s",
            m.first
        ));
    }
    if m.max_gap > 5.0 {
        fails.push(format!("solution gap {:.1} s > 5 s (freeze)", m.max_gap));
    }
    if m.pre_fix_rate < 0.9 {
        fails.push(format!(
            "fix rate before handover {:.3} < 0.9",
            m.pre_fix_rate
        ));
    }
    if m.recovery > spec.recover {
        fails.push(format!(
            "fix not held again until {:.1} s after handover > {} s",
            m.recovery, spec.recover
        ));
    }
    if m.nonfix_epochs > spec.max_nonfix {
        fails.push(format!(
            "{} non-fixed epochs after handover > {}",
            m.nonfix_epochs, spec.max_nonfix
        ));
    }
    if m.nsat_after < spec.min_nsat {
        fails.push(format!(
            "median satellites {:.1} < {}",
            m.nsat_after, spec.min_nsat
        ));
    }
    assert!(fails.is_empty(), "{} gate failures: {fails:?}", spec.name);

    /* upstream rtkrcv_handover_<case>_sat_usage_check: detailed status of the
    same replay vs the upstream post twin. upstream has no twin for the
    mcla_e_merge variant (post mcla_e runs l6_merge = 0). */
    if spec.name != "mcla_e_merge" {
        assert!(
            stat.is_file(),
            "statlevel2 lane must produce the detailed status file"
        );
        let stat_text = std::fs::read_to_string(&stat).unwrap();
        let oracle = format!(
            "tests/data/rtksvr_handover/handover_{}_post.stat.gz",
            spec.manifest_case
        );
        let (sat_usage_ok, sat_usage_report) =
            sat_usage_helper::compare_rt_stat_with_upstream_post_at(&stat_text, &oracle);
        eprintln!(
            "{} sat_usage report:
{sat_usage_report}",
            spec.name
        );
        assert!(
            sat_usage_ok,
            "upstream rtkrcv_handover_{}_sat_usage_check gates failed",
            spec.manifest_case
        );
    }
}

macro_rules! handover_case {
    ($fname:ident, $case:expr) => {
        #[test]
        #[ignore]
        fn $fname() {
            let spec = CASES.iter().find(|c| c.name == $case).unwrap();
            check_case(spec);
        }
    };
}

handover_case!(handover_d9c_m_lane, "d9c_m");
handover_case!(handover_d9c_s_lane, "d9c_s");
handover_case!(handover_mcla_a_lane, "mcla_a");
handover_case!(handover_mcla_e_lane, "mcla_e");
handover_case!(handover_mcla_o_lane, "mcla_o");
handover_case!(handover_mcla_e_merge_lane, "mcla_e_merge");

/// fixture contract: the committed capture slices, tags and manifest are
/// byte-identical copies of the upstream handover-v1 release asset payloads
/// (size + sha256 pinning, see .provenance).
#[test]
fn handover_fixture_matches_upstream_release_contract() {
    use std::io::Read;
    let cases = [
        (
            "G5P3286m_15m.sbf",
            2532944usize,
            "dc13eec97ef75cbc72b9c6b059ea6db63fa1e02e8d5980cbc5c28aab39fc0031",
        ),
        (
            "G5P3286s_15m.sbf",
            3016196,
            "d1c3366521daa41843965c6ce6d2c2a4e9787baae72757e1ad19dd726a731811",
        ),
        (
            "MCLA286a_15m.sbf",
            2700876,
            "e0528b76e9b2068b159a5a7e30ef6d8b29c870b18abaf575acfed24425834a39",
        ),
        (
            "MCLA286e_15m.sbf",
            2293596,
            "95ffacd0ef0f8b634e04ed21419d4f9addbbaf0eada17dd6dbabcbc55e79c0eb",
        ),
        (
            "MCLA286o_15m.sbf",
            2316500,
            "58ced072752c332f6a2b1caa0e06f3ab642db5ea45fb16d75c56fc97e50ff7d0",
        ),
        (
            "D9C1286m_15m.ubx",
            669328,
            "6e7b6cc7072b0861f95260c323764a5dee99e75eb314665e1926390722fe3cba",
        ),
        (
            "D9C1286s_15m.ubx",
            669056,
            "eb757e112b5da4ab4d988e6d2fa11beb7802c649ba99c89380634466d6886b70",
        ),
        (
            "handover_manifest.json",
            0,
            "21af1ce901795d9248922d8b0f7d1976c328d0a82ee0d8df541eace971030e3e",
        ),
    ];
    for (name, size, sha) in cases {
        let mut data = Vec::new();
        std::fs::File::open(data_dir().join(name))
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        if size > 0 {
            assert_eq!(data.len(), size, "{name} size mismatch vs manifest");
        }
        assert_eq!(sha256_hex(&data), sha, "{name} sha256 mismatch");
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
