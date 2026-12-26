//! golden: upstream `rtkrcv_rt_empty_epoch` realtime integration harness (#382).
//!
//! The FUET284f_200s.sbf rover slice (dataset rtksvr_empty-v1) decodes with no
//! observations at TOW 21399-21448 (signal blockage). The upstream regression
//! gates the NMEA output on behavior, not accuracy: GGA times strictly
//! increasing, no solution inside the empty window, output on both sides of
//! the gap. Run explicitly with
//! `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_empty_epoch_utest -- --ignored --nocapture`.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtksvr_empty")
}

/// fidelity: check_rtksvr_empty_epoch.py — UTC time of day [s] of each GGA in
/// file order.
fn gga_seconds(path: &Path) -> Vec<f64> {
    let mut secs = Vec::new();
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        if !line.starts_with("$GPGGA") && !line.starts_with("$GNGGA") {
            continue;
        }
        let hms = line.split(',').nth(1).unwrap_or("");
        if hms.len() < 6 {
            continue;
        }
        let (Ok(h), Ok(m), Ok(s)) = (
            hms[..2].parse::<f64>(),
            hms[2..4].parse::<f64>(),
            hms[4..].parse::<f64>(),
        ) else {
            continue;
        };
        secs.push(h * 3600.0 + m * 60.0 + s);
    }
    secs
}

/// fidelity: check_rtksvr_empty_epoch.py gates. Returns the failure messages;
/// an empty vector means the upstream checker would pass.
fn check_empty_epoch(path: &Path, gap_start: f64, gap_end: f64) -> Vec<String> {
    let secs = gga_seconds(path);
    let mut fail = Vec::new();
    let repeats: Vec<(f64, f64)> = secs
        .iter()
        .zip(secs.iter().skip(1))
        .filter(|(a, b)| b <= a)
        .map(|(a, b)| (*a, *b))
        .collect();
    if !repeats.is_empty() {
        fail.push(format!(
            "{} GGA not after the previous one (first {} -> {})",
            repeats.len(),
            repeats[0].0,
            repeats[0].1
        ));
    }
    let inside: Vec<f64> = secs
        .iter()
        .copied()
        .filter(|s| *s >= gap_start - 0.005 && *s <= gap_end + 0.005)
        .collect();
    if !inside.is_empty() {
        fail.push(format!(
            "{} GGA inside the empty window (first {})",
            inside.len(),
            inside[0]
        ));
    }
    let before = secs.iter().filter(|s| **s < gap_start).count();
    let after = secs.iter().filter(|s| **s > gap_end).count();
    if before < 30 {
        fail.push(format!("only {before} GGA before the gap (expected >= 30)"));
    }
    if after < 30 {
        fail.push(format!("only {after} GGA after the gap (expected >= 30)"));
    }
    eprintln!(
        "GGA {}: before gap {before}, after gap {after}, inside {}, not increasing {}",
        secs.len(),
        inside.len(),
        repeats.len()
    );
    fail
}

fn count_gga_sentences(path: &Path) -> usize {
    gga_seconds(path).len()
}

fn run_empty_lane(out: &Path) {
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_empty_epoch.template.toml")).unwrap();
    let rover = dir.join("FUET284f_200s.sbf");
    let text = template
        .replace("{{ROVER}}", rover.to_str().unwrap())
        .replace("{{OUT}}", out.to_str().unwrap());
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    svr.start_with_config(&cfg).unwrap();
    /* upstream replays the tagless file as fast as it reads: 200 s of rover
    data finish in a few wall-clock seconds. Watch for output stabilization. */
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let mut last_n = 0usize;
    let mut last_change = std::time::Instant::now();
    loop {
        let n = count_gga_sentences(out);
        if n != last_n {
            last_n = n;
            last_change = std::time::Instant::now();
        }
        if (n > 0 && last_change.elapsed() >= std::time::Duration::from_secs(8))
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    svr.stop();
}

/// fixture contract: the committed rover slice is the upstream release asset
/// payload, byte-identical (size + sha256 pinning).
#[test]
fn empty_fixture_matches_upstream_release_contract() {
    use std::io::Read;
    let path = data_dir().join("FUET284f_200s.sbf");
    let mut data = Vec::new();
    std::fs::File::open(&path)
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    assert_eq!(
        data.len(),
        351788,
        "fixture size must match the release asset"
    );
    /* sha256 dcf846fc… of the release asset payload; see the
    provenance file. */
    let hash = sha256_of(&data);
    assert_eq!(
        hash, "dcf846fc5071df1baf1feb8ed1932e79961222f42e8ef93a9b00a351b11c3223",
        "fixture payload must match the upstream release asset"
    );
}

fn sha256_of(data: &[u8]) -> String {
    /* tiny sha256 implementation pinning the fixture without pulling a dev
    dependency into the workspace */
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
    let bitlen = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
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
fn empty_config_parses_upstream_snr_mask() {
    let template =
        std::fs::read_to_string(data_dir().join("rtkrcv_empty_epoch.template.toml")).unwrap();
    let cfg = load_config_str(&template, true).unwrap();
    assert_eq!(cfg.sys.prcopt.snrmask.ena[0], 1);
    assert_eq!(cfg.sys.prcopt.snrmask.mask[0][0], 10.0);
    assert_eq!(cfg.sys.prcopt.snrmask.mask[1][4], 30.0);
    assert_eq!(cfg.sys.prcopt.snrmask.mask[2][8], 30.0);
}

/// upstream oracle capture: 133 GGA, before gap 84, after gap 49, inside 0,
/// not increasing 0 (`OK: no solution written for empty rover epochs`).
#[test]
#[ignore]
fn empty_epoch_lane_matches_upstream_behavioral_gates() {
    let out = std::env::temp_dir().join(format!(
        "mrtk-rs-empty-epoch-{}-{}.nmea",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_file(&out);
    run_empty_lane(&out);
    let fail = check_empty_epoch(&out, 21381.0, 21430.0);
    assert!(
        fail.is_empty(),
        "upstream behavioral gates failed: {fail:?}"
    );
    /* fidelity: upstream oracle epoch count. The lane writes exactly one GGA
    per non-empty rover epoch; the count pins replay completeness. */
    let n = count_gga_sentences(&out);
    assert_eq!(n, 133, "upstream oracle produced 133 GGA epochs, got {n}");
    /* full upstream replay oracle: SNR-mask consumption is user-visible here.
    Before the SPP seed applied the configured L2 mask, Rust kept G28 (L2 C/N0
    29 dBHz below the 30 dBHz high-elevation mask) while upstream excluded it;
    the mean 3D difference was 1.764 m. With upstream snrmask semantics the
    complete 798-line NMEA stream is byte-identical. */
    let oracle = std::fs::read(data_dir().join("upstream_empty_epoch_oracle.nmea")).unwrap();
    let got = std::fs::read(&out).unwrap();
    assert_eq!(
        got, oracle,
        "complete NMEA output must match the upstream replay oracle byte-for-byte"
    );
}
