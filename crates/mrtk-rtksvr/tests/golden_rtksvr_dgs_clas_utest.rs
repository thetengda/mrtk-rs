//! golden: upstream `rtkrcv_rt_dgs_clas` integration harness (#570).
//!
//! Rust counterpart of the upstream CTest lane: the five-minute cut
//! `D203329g_5m.{rtcm3,dgs}` of dataset ma10p_dgs-v1 (DATAGNSS MA-10P) replayed
//! with time tags at x10, the rover in RTCM3 (MSM7 + ephemerides) and the
//! correction stream in the DGS format feeding the CLAS engine. The official
//! gates are behavioural (`check_dgs_replay.py --min-epochs 270 --first-fix 60
//! --min-fix 200`), plus the captured upstream oracle shape (295 epochs,
//! fix/float/single 285/5/5, first fix at 11 s). The lane is intentionally
//! `#[ignore]`: run it explicitly with
//! `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_dgs_clas_utest -- --ignored --nocapture`.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtksvr_dgs")
}

fn work022() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work022")
}

fn fixture239() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas239_full")
}

/// fidelity: check_dgs_replay.read_pos — (tow, quality) of the non-comment
/// rows of an llh .pos file in TOW time format.
fn read_pos(path: &Path) -> Vec<(f64, i32)> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            Some((
                f.get(1)?.parse::<f64>().ok()?,
                f.get(5)?.parse::<i32>().ok()?,
            ))
        })
        .collect()
}

fn run_dgs_lane(out: &Path) {
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_dgs_clas.template.toml")).unwrap();
    let rover = dir.join("D203329g_5m.rtcm3");
    let corr = dir.join("D203329g_5m.dgs");
    let text = template
        .replace("{{ROVER}}", rover.to_str().unwrap())
        .replace("{{CORR}}", corr.to_str().unwrap())
        .replace("{{OUT}}", out.to_str().unwrap())
        .replace("{{WORK022}}", work022().to_str().unwrap())
        .replace("{{FIXTURE239}}", fixture239().to_str().unwrap());
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    svr.start_with_config(&cfg).unwrap();
    /* upstream replays at x10: 300 s of data finish in about 30 wall-clock
    seconds. Watch for output stabilization like the official run script. */
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    let mut last_n = 0usize;
    let mut last_change = std::time::Instant::now();
    loop {
        let n = read_pos(out).len();
        if n != last_n {
            last_n = n;
            last_change = std::time::Instant::now();
        }
        if (n > 0 && last_change.elapsed() >= std::time::Duration::from_secs(12))
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    svr.stop();
}

/// fixture contract: the committed rover/correction slices and their replay
/// tags are byte-identical copies of the upstream ma10p_dgs-v1 fixture
/// payloads (size + sha256 pinning, see .provenance).
#[test]
fn dgs_fixture_matches_upstream_release_contract() {
    use std::io::Read;
    let cases = [
        (
            "D203329g_5m.rtcm3",
            418765usize,
            "dfc8b742de4c1ee6df7647235f95351df7ce6a98adfea775f5486b8c87e0976e",
        ),
        (
            "D203329g_5m.rtcm3.tag",
            24156,
            "dcb67345df253057bfbe89ad8700d8771388da36f6b58fc991d517834d4d4b30",
        ),
        (
            "D203329g_5m.dgs",
            244800,
            "ec3a17f1421085225ce01b31a546304e73496e426fb950ec7d9bcf923b8e91c0",
        ),
        (
            "D203329g_5m.dgs.tag",
            7276,
            "e922a6da4dddd821fc83db9b77cf80dd2f75b3abc4c959da74575c114496d891",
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

/// minimal sha256 (no external dependency in this test crate).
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
fn dgs_clas_lane_matches_upstream_behavioral_gates() {
    let out = std::env::temp_dir().join("rtksvr_dgs_lane_out.pos");
    let _ = std::fs::remove_file(&out);
    run_dgs_lane(&out);
    let rows = read_pos(&out);
    assert!(!rows.is_empty(), "lane produced no solution rows at all");

    /* official gates: check_dgs_replay.py --min-epochs 270 --first-fix 60
    --min-fix 200 */
    let fixed: Vec<f64> = rows
        .iter()
        .filter(|(_, q)| *q == 1)
        .map(|(t, _)| *t)
        .collect();
    let first_fix = fixed.first().map(|t| t - rows[0].0);
    let nfix = fixed.len();
    let nfloat = rows.iter().filter(|(_, q)| *q == 2).count();
    let nsingle = rows.iter().filter(|(_, q)| *q == 5).count();
    eprintln!(
        "epochs {}, fix/float/single {}/{}/{}, first fix {:?} s",
        rows.len(),
        nfix,
        nfloat,
        nsingle,
        first_fix
    );
    assert!(rows.len() >= 270, "{} epochs < 270", rows.len());
    assert!(
        first_fix.is_some() && first_fix.unwrap() <= 60.0,
        "first fix {first_fix:?} s > 60 s"
    );
    assert!(nfix >= 200, "{nfix} fixed epochs < 200");

    /* captured upstream oracle (committed upstream_oracle.pos): 295 epochs,
    fix/float/single 285/5/5, first fix at 11 s. Epoch-set and per-epoch
    (quality, ns) parity are hard parity gates; positions are display-precision
    compared with the documented sub-mm boundary registered in ledger.md. */
    assert_eq!(rows.len(), 295, "epoch count diverges from upstream oracle");
    assert_eq!(
        (nfix, nfloat, nsingle),
        (285, 5, 5),
        "quality histogram diverges from upstream oracle"
    );
    assert_eq!(
        first_fix,
        Some(11.0),
        "first-fix epoch diverges from oracle"
    );

    let oracle = read_pos_full(&data_dir().join("upstream_oracle.pos"));
    let mine = read_pos_full(&out);
    let oracle_tows: std::collections::BTreeSet<u64> = oracle.iter().map(|r| r.tow_key).collect();
    let mine_tows: std::collections::BTreeSet<u64> = mine.iter().map(|r| r.tow_key).collect();
    assert_eq!(
        mine_tows, oracle_tows,
        "epoch-set divergence against upstream oracle"
    );
    let mut qns_mismatch = 0usize;
    let mut exact = 0usize;
    let mut max3d = 0.0f64;
    for o in &oracle {
        let m = mine.iter().find(|r| r.tow_key == o.tow_key).unwrap();
        if m.quality != o.quality || m.ns != o.ns {
            qns_mismatch += 1;
        }
        if m.line == o.line {
            exact += 1;
        }
        let dlat = (o.lat - m.lat) * 111132.0;
        let dlon = (o.lon - m.lon) * 111132.0 * o.lat.to_radians().cos();
        let dh = o.h - m.h;
        let d3 = (dlat * dlat + dlon * dlon + dh * dh).sqrt();
        if d3 > max3d {
            max3d = d3;
        }
    }
    eprintln!(
        "oracle parity: exact lines {exact}/295, (Q,ns) mismatches {qns_mismatch}, max3d {max3d:.4} m"
    );
    assert_eq!(qns_mismatch, 0, "(Q,ns) parity divergence");
    /* documented boundary: 7/295 rows carry a 0.1 mm last-digit height
    residual (mean3d 0.0000 m); the tripwire stays an order of magnitude
    above so a real regression still fails. */
    assert!(
        max3d < 0.001,
        "position divergence beyond the documented boundary: {max3d}"
    );
}

struct PosRow {
    tow_key: u64,
    quality: i32,
    ns: i32,
    lat: f64,
    lon: f64,
    h: f64,
    line: String,
}

fn read_pos_full(path: &Path) -> Vec<PosRow> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            Some(PosRow {
                tow_key: (f.get(1)?.parse::<f64>().ok()? * 1000.0).round() as u64,
                quality: f.get(5)?.parse::<i32>().ok()?,
                ns: f.get(6)?.parse::<i32>().ok()?,
                lat: f.get(2)?.parse::<f64>().ok()?,
                lon: f.get(3)?.parse::<f64>().ok()?,
                h: f.get(4)?.parse::<f64>().ok()?,
                line: l.trim_end().to_string(),
            })
        })
        .collect()
}
