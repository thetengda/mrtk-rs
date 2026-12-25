//! golden: upstream `rtkrcv_lg290p_madoca` integration harness (#571).
//!
//! Rust counterpart of the upstream CTest lane: 10 min of one Quectel LG290P
//! port byte stream (RTCM3 MSM7 obs+ephemerides, QGC-RAW-QZSSL6 MADOCA L6E,
//! NAV-TIME, NMEA) replayed at x10 through the realtime PPP filter. The
//! official gates (`check_has_ppp.py`) are behavioural: solution availability
//! (>= 90% of 600 epochs), every epoch Q=6 (PPP float), h95/v95 of the last
//! 4 minutes against the CR-G5 reference, mean satellite count >= 20. The
//! lane is intentionally `#[ignore]`: run explicitly with
//! `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_lg290p_utest -- --ignored --nocapture`.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtksvr_lg290p")
}

/// CR-G5 antenna reference ECEF, upstream `_HAS296_REF_XYZ` (the lg290p lane
/// shares the handover/g5p3 antenna reference).
const REF_XYZ: [f64; 3] = [-3961905.1685, 3348992.7560, 3698212.4291];

struct PosRow {
    lat: f64,
    lon: f64,
    h: f64,
    q: i32,
    ns: i32,
}

fn read_pos(path: &Path) -> Vec<PosRow> {
    let mut rows = Vec::new();
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        if line.starts_with('%') || line.trim().is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() < 7 {
            continue;
        }
        let row = PosRow {
            lat: p[2].parse().unwrap_or(f64::NAN),
            lon: p[3].parse().unwrap_or(f64::NAN),
            h: p[4].parse().unwrap_or(f64::NAN),
            q: p[5].parse().unwrap_or(0),
            ns: p[6].parse().unwrap_or(0),
        };
        if row.lat.is_nan() {
            continue;
        }
        rows.push(row);
    }
    rows
}

/// fixture contract: the committed stream+tag are byte-identical copies of
/// the upstream lg290p-v1 release asset payloads.
#[test]
fn lg290p_fixture_matches_upstream_release_contract() {
    use std::io::Read;
    let cases = [
        (
            "LG29338g_10m.qgc",
            "7075cd08ca58cd0afb23816a3e4ab6b08b460caa73c5272574b200eec0f33ee9",
        ),
        (
            "LG29338g_10m.qgc.tag",
            "334bd21257cdd4ddbb06c063b41129c003306c7ae188a16ec794a56014f9f0f1",
        ),
    ];
    for (name, sha) in cases {
        let mut data = Vec::new();
        std::fs::File::open(data_dir().join(name))
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(sha256_hex(&data), sha, "{name} sha256 mismatch");
    }
}

fn run_lane_template(out: &Path, template_name: &str) {
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join(template_name)).unwrap();
    let rover = dir.join("LG29338g_10m.qgc");
    let text = template
        .replace("{{ROVER}}", rover.to_str().unwrap())
        .replace("{{OUT}}", out.to_str().unwrap());
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    svr.start_with_config(&cfg).unwrap();
    /* upstream replays at x10: 10 min of data finish in about 60 wall-clock
    seconds; the official run script allows 120 s. */
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    let mut last_len = 0u64;
    let mut last_change = std::time::Instant::now();
    loop {
        let len = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        if len != last_len {
            last_len = len;
            last_change = std::time::Instant::now();
        }
        if (len > 0 && last_change.elapsed() >= std::time::Duration::from_secs(12))
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    svr.stop();
}

fn run_lane(out: &Path) {
    run_lane_template(out, "rtkrcv_lg290p_madoca.template.toml");
}

/* shared official gates of the lg290p lanes (check_has_ppp.py):
availability >= 0.90 of 600, all Q=6, last-4min h95/v95 vs ref, mean ns. */
fn check_lg290p_gates(tag: &str, rows: &[PosRow], min_ns: f64) {
    let ratio = rows.len() as f64 / 600.0;
    let qbad = rows.iter().filter(|r| r.q != 6).count();
    let refpos = mrtk_core::coord::ecef2pos(&REF_XYZ);
    let nwin = 240usize.min(rows.len());
    let win = &rows[rows.len() - nwin..];
    let mut herrs = Vec::new();
    let mut verrs = Vec::new();
    for r in win {
        let xyz = mrtk_core::coord::pos2ecef(&[r.lat.to_radians(), r.lon.to_radians(), r.h]);
        let dxyz = [
            xyz[0] - REF_XYZ[0],
            xyz[1] - REF_XYZ[1],
            xyz[2] - REF_XYZ[2],
        ];
        let enu = mrtk_core::coord::ecef2enu(&refpos, &dxyz);
        herrs.push((enu[0] * enu[0] + enu[1] * enu[1]).sqrt());
        verrs.push(enu[2].abs());
    }
    herrs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    verrs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95 = |v: &[f64]| v[((v.len() as f64 * 0.95).ceil() as usize).min(v.len()) - 1];
    let h95 = p95(&herrs);
    let v95 = p95(&verrs);
    let mean_ns = rows.iter().map(|r| r.ns as f64).sum::<f64>() / rows.len() as f64;
    eprintln!(
        "{tag}: epochs {} ratio {:.3} qbad {} h95 {:.3} v95 {:.3} mean_ns {:.1}",
        rows.len(),
        ratio,
        qbad,
        h95,
        v95,
        mean_ns
    );
    let mut fails = Vec::new();
    if ratio < 0.90 {
        fails.push(format!("availability {ratio:.3} < 0.90"));
    }
    if qbad > 0 {
        fails.push(format!("{qbad} epochs not Q=6"));
    }
    if h95 > 2.0 {
        fails.push(format!("h95 {h95:.3} > 2.0"));
    }
    if v95 > 3.0 {
        fails.push(format!("v95 {v95:.3} > 3.0"));
    }
    if mean_ns < min_ns {
        fails.push(format!("mean ns {mean_ns:.1} < {min_ns}"));
    }
    assert!(fails.is_empty(), "official gates failed: {fails:?}");
}

/// golden: upstream `rtkrcv_lg290p_has` — same lg290p 10-minute port stream,
/// but the gal-has configuration (conf/has/run_gal_has.toml). The HAS
/// corrections are receiver-recovered QGC-RAW-HASE6 frames taking the ret18
/// path (bypassing server-side Reed-Solomon page collection, exactly as
/// upstream). Gates identical to the madoca lane except min mean ns 9.
#[test]
#[ignore]
fn lg290p_has_lane_passes_upstream_behavioral_gates() {
    let out = std::env::temp_dir().join("rtksvr_lg290p_has_out.pos");
    let _ = std::fs::remove_file(&out);
    run_lane_template(&out, "rtkrcv_lg290p_has.template.toml");
    let rows = read_pos(&out);
    assert!(!rows.is_empty(), "lane produced no solution rows");
    check_lg290p_gates("lg290p_has", &rows, 9.0);

    /* informational oracle comparison (non-bit-reproducible class, see
    upstream_oracle_has.provenance) */
    let oracle = read_pos(&data_dir().join("upstream_oracle_has.pos"));
    /* tail-aligned: the Rust run can emit one extra first epoch (06:20:09)
    before the oracle start — pacing artifact, not a behavioural difference */
    let qn = rows
        .iter()
        .skip(rows.len().saturating_sub(oracle.len()))
        .zip(oracle.iter())
        .filter(|(a, b)| a.q != b.q || a.ns != b.ns)
        .count();
    eprintln!(
        "oracle comparison: oracle epochs {} (Q,ns) mismatches {qn}",
        oracle.len()
    );
}

#[test]
#[ignore]
fn lg290p_madoca_lane_passes_upstream_behavioral_gates() {
    let out = std::env::temp_dir().join("rtksvr_lg290p_out.pos");
    let _ = std::fs::remove_file(&out);
    run_lane(&out);
    let rows = read_pos(&out);
    assert!(!rows.is_empty(), "lane produced no solution rows");

    /* gate 1: availability >= 0.90 of 600 expected epochs */
    let ratio = rows.len() as f64 / 600.0;
    /* gate 2: every epoch Q=6 */
    let qbad = rows.iter().filter(|r| r.q != 6).count();
    /* gate 3: h95/v95 over the last 4 minutes (240 rows at 1 Hz) vs ref xyz */
    let refpos = mrtk_core::coord::ecef2pos(&REF_XYZ);
    let nwin = 240usize.min(rows.len());
    let win = &rows[rows.len() - nwin..];
    let mut herrs = Vec::new();
    let mut verrs = Vec::new();
    for r in win {
        let xyz = mrtk_core::coord::pos2ecef(&[r.lat.to_radians(), r.lon.to_radians(), r.h]);
        let dxyz = [
            xyz[0] - REF_XYZ[0],
            xyz[1] - REF_XYZ[1],
            xyz[2] - REF_XYZ[2],
        ];
        let enu = mrtk_core::coord::ecef2enu(&refpos, &dxyz);
        herrs.push((enu[0] * enu[0] + enu[1] * enu[1]).sqrt());
        verrs.push(enu[2].abs());
    }
    herrs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    verrs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95 = |v: &[f64]| v[((v.len() as f64 * 0.95).ceil() as usize).min(v.len()) - 1];
    let h95 = p95(&herrs);
    let v95 = p95(&verrs);
    /* gate 4: mean ns over the whole run */
    let mean_ns = rows.iter().map(|r| r.ns as f64).sum::<f64>() / rows.len() as f64;

    eprintln!(
        "lg290p_madoca: epochs {} ratio {:.3} qbad {} h95 {:.3} v95 {:.3} mean_ns {:.1}",
        rows.len(),
        ratio,
        qbad,
        h95,
        v95,
        mean_ns
    );

    let mut fails = Vec::new();
    if ratio < 0.90 {
        fails.push(format!("availability {ratio:.3} < 0.90"));
    }
    if qbad > 0 {
        fails.push(format!("{qbad} epochs not Q=6"));
    }
    if h95 > 2.0 {
        fails.push(format!("h95 {h95:.3} > 2.0"));
    }
    if v95 > 3.0 {
        fails.push(format!("v95 {v95:.3} > 3.0"));
    }
    if mean_ns < 20.0 {
        fails.push(format!("mean ns {mean_ns:.1} < 20"));
    }
    assert!(fails.is_empty(), "official gates failed: {fails:?}");

    /* informational oracle comparison: the committed upstream oracle (fresh
    x10 capture, informational non-bit-reproducible — see upstream_oracle
    .provenance) shares the epoch count and the (Q,ns) sequence on this
    capture; positions are pacing-dominated and only reported. */
    let oracle = read_pos(&data_dir().join("upstream_oracle.pos"));
    let qn = rows
        .iter()
        .zip(oracle.iter())
        .filter(|(a, b)| a.q != b.q || a.ns != b.ns)
        .count();
    eprintln!(
        "oracle comparison: oracle epochs {} (Q,ns) mismatches {qn}",
        oracle.len()
    );
    /* the epoch count itself is not reproducible at x10 pacing: consecutive
    Rust runs produced 584 and 585 (correction-arrival wall-clock race, the
    same class upstream documents). The comparison stays informational; the
    hard parity evidence for this lane is the byte-exact x2 oracle of the
    ledger task68 entries. */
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
