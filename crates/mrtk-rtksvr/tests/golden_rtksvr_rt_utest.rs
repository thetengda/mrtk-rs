//! golden: upstream `rtkrcv_rt` integration harness — realtime MADOCA PPP-AR.
//!
//! Rust counterpart of the upstream CTest lane: one hour of MALIB Septentrio
//! SBF (rover obs/nav + a second SBF carrying the MADOCA L6E correction
//! stream) replayed at x10 through the realtime ppp-kine filter with
//! continuous ambiguity resolution. The official gate (`rtkrcv_rt_check`)
//! compares the replay against the upstream post-processing twin
//! (`malib_ppp_twin`) with compare_pos semantics: skip the first 600 epochs,
//! 3D RMS under 0.06 m, fix-rate (Q=1) drop within 5 points, at most 150
//! missing reference epochs. The lane is intentionally `#[ignore]`: run
//! explicitly with
//! `cargo test --release -p mrtk-rtksvr --test golden_rtksvr_rt_utest -- --ignored --nocapture`.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;

#[path = "sat_usage_helper/mod.rs"]
mod sat_usage_helper;
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtksvr_rt")
}

struct PosRow {
    time_key: String,
    lat: f64,
    lon: f64,
    h: f64,
    q: i32,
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
            time_key: format!("{} {}", p[0], p[1]),
            lat: p[2].parse().unwrap_or(f64::NAN),
            lon: p[3].parse().unwrap_or(f64::NAN),
            h: p[4].parse().unwrap_or(f64::NAN),
            q: p[5].parse().unwrap_or(0),
        };
        if row.lat.is_nan() {
            continue;
        }
        rows.push(row);
    }
    rows
}

fn llh2ecef(lat: f64, lon: f64, h: f64) -> [f64; 3] {
    let a = 6378137.0f64;
    let f = 1.0 / 298.257223563;
    let e2 = f * (2.0 - f);
    let (sl, cl) = (lat.sin(), lat.cos());
    let n = a / (1.0 - e2 * sl * sl).sqrt();
    [
        (n + h) * cl * lon.cos(),
        (n + h) * cl * lon.sin(),
        (n * (1.0 - e2) + h) * sl,
    ]
}

/// fixture contract: the committed streams+tags are byte-identical copies of
/// the upstream MALIB_OSS_data release asset payloads.
#[test]
fn rt_fixture_matches_upstream_release_contract() {
    use std::io::Read;
    let cases = [
        (
            "MALIB_OSS_data_obsnav_240822-1100.sbf",
            "d904ef65737301a4bd9edbae95bc2d13aec7aa47eee1a0f1bc8ec4762e067eef",
        ),
        (
            "MALIB_OSS_data_l6e_240822-1100.sbf",
            "e274c70660db33c6be65d28ec2b3bf581769ec94d1b29a49950642490c32f363",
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

#[test]
fn rt_config_loads_satellite_antenna_pcv_into_ppp_engine() {
    let dir = data_dir();
    let out = std::env::temp_dir().join(format!(
        "rtksvr_rt_antenna_probe_{}.pos",
        std::process::id()
    ));
    let template = std::fs::read_to_string(dir.join("rtkrcv_rt.template.toml")).unwrap();
    let text = template
        .replace(
            "{{ROVER}}",
            dir.join("MALIB_OSS_data_obsnav_240822-1100.sbf")
                .to_str()
                .unwrap(),
        )
        .replace(
            "{{L6E}}",
            dir.join("MALIB_OSS_data_l6e_240822-1100.sbf")
                .to_str()
                .unwrap(),
        )
        .replace("{{OUT}}", out.to_str().unwrap())
        .replace(
            "{{ATX}}",
            dir.join("igs14_20230719_KMD_add.atx").to_str().unwrap(),
        );
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    svr.start_with_config(&cfg).unwrap();
    let worker = svr.worker.as_ref().expect("configured worker").clone();
    let has_g10_pcv = {
        let w = worker.lock().unwrap();
        w.ppp_engine
            .as_ref()
            .expect("ppp-kine engine")
            .satpcv
            .get(9)
            .and_then(|pcv| pcv.as_ref())
            .is_some()
    };
    assert!(
        has_g10_pcv,
        "upstream readant must populate the realtime PPP satellite PCV for G10"
    );
    svr.stop();
    let _ = std::fs::remove_file(out);
}

fn run_lane(out: &Path, stat: Option<&Path>) {
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_rt.template.toml")).unwrap();
    let text = template
        .replace(
            "{{ROVER}}",
            dir.join("MALIB_OSS_data_obsnav_240822-1100.sbf")
                .to_str()
                .unwrap(),
        )
        .replace(
            "{{L6E}}",
            dir.join("MALIB_OSS_data_l6e_240822-1100.sbf")
                .to_str()
                .unwrap(),
        )
        .replace("{{OUT}}", out.to_str().unwrap())
        .replace(
            "{{ATX}}",
            dir.join("igs14_20230719_KMD_add.atx").to_str().unwrap(),
        );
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
    /* The fixture's .tag files are already time-compressed by about x4.9
    (roughly 732 capture-wall seconds for the one-hour data span) and wrap at
    720000 ms, so the configured x10 replay completes in about 75 wall-clock
    seconds, not 370. On a loaded VM the time-tag pacing can fall further
    behind wall-clock; the deadline covers the observed slow rate. EOF exits
    early through the output stabilization below. */
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1500);
    let mut last_len = 0u64;
    let mut last_change = std::time::Instant::now();
    loop {
        let len = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        if len != last_len {
            last_len = len;
            last_change = std::time::Instant::now();
        }
        if (len > 0 && last_change.elapsed() >= std::time::Duration::from_secs(15))
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    svr.stop();
    if stat.is_some() {
        svr.close_solution_stat();
    }
}

#[test]
#[ignore]
fn rt_lane_passes_upstream_behavioral_gates() {
    let out = std::env::temp_dir().join("rtksvr_rt_out.pos");
    let stat = std::env::temp_dir().join("rtksvr_rt_out.stat");
    let _ = std::fs::remove_file(&out);
    run_lane(&out, Some(&stat));
    let rows = read_pos(&out);
    assert!(!rows.is_empty(), "lane produced no solution rows");

    /* upstream rtkrcv_rt_sat_usage_check: detailed status of the same replay
    vs the upstream post-processing twin (malib_ppp_twin.stat.gz oracle). */
    assert!(
        stat.is_file(),
        "statlevel2 lane must produce the detailed status file"
    );
    let stat_text = std::fs::read_to_string(&stat).unwrap();
    let (sat_usage_ok, sat_usage_report) = sat_usage_helper::compare_rt_stat_with_upstream_post_at(
        &stat_text,
        "tests/data/rtksvr_rt/malib_ppp_twin.stat.gz",
    );
    eprintln!("rt sat_usage report:\n{sat_usage_report}");
    assert!(
        sat_usage_ok,
        "upstream rtkrcv_rt_sat_usage_check gates failed"
    );

    /* official compare_pos gates vs the upstream post-twin oracle: skip the
    first 600 reference epochs, 3D RMS < 0.06 m over common epochs, Q1
    fix-rate drop within 5 points, missing reference epochs <= 150 */
    let twin = read_pos(&data_dir().join("upstream_twin_oracle.pos"));
    let ref_skip: Vec<&PosRow> = twin.iter().skip(600).collect();
    let test_map: std::collections::HashMap<&str, &PosRow> =
        rows.iter().map(|r| (r.time_key.as_str(), r)).collect();
    let mut common = Vec::new();
    let mut missing = 0usize;
    let mut ref_fix = 0usize;
    for r in &ref_skip {
        if r.q == 1 {
            ref_fix += 1;
        }
        match test_map.get(r.time_key.as_str()) {
            Some(t) => common.push((*r, *t)),
            None => missing += 1,
        }
    }
    assert!(!common.is_empty(), "no common epochs with the twin oracle");
    /* ENU RMS over common epochs (reference coordinates as the origin) */
    let mut se = [0.0f64; 3];
    let mut test_fix = 0usize;
    for (r, t) in &common {
        if t.q == 1 {
            test_fix += 1;
        }
        let ref_xyz = llh2ecef(r.lat.to_radians(), r.lon.to_radians(), r.h);
        let xyz = llh2ecef(t.lat.to_radians(), t.lon.to_radians(), t.h);
        let d = [
            xyz[0] - ref_xyz[0],
            xyz[1] - ref_xyz[1],
            xyz[2] - ref_xyz[2],
        ];
        let lat0 = r.lat.to_radians();
        let lon0 = r.lon.to_radians();
        let (sl, cl) = (lon0.sin(), lon0.cos());
        let (sb, cb) = (lat0.sin(), lat0.cos());
        let e = -sl * d[0] + cl * d[1];
        let n = -sb * cl * d[0] - sb * sl * d[1] + cb * d[2];
        let u = cb * cl * d[0] + cb * sl * d[1] + sb * d[2];
        se[0] += e * e;
        se[1] += n * n;
        se[2] += u * u;
    }
    let nc = common.len() as f64;
    let rms3d = (se[0] / nc + se[1] / nc + se[2] / nc).sqrt();
    let ref_fix_rate = 100.0 * ref_fix as f64 / ref_skip.len() as f64;
    let test_fix_rate = 100.0 * test_fix as f64 / common.len() as f64;
    let fix_delta = test_fix_rate - ref_fix_rate;

    eprintln!(
        "rt: rows {} common {} missing {} rms3d {:.4} ref_fix {:.2}% test_fix {:.2}% delta {:+.2}%",
        rows.len(),
        common.len(),
        missing,
        rms3d,
        ref_fix_rate,
        test_fix_rate,
        fix_delta
    );

    let mut fails = Vec::new();
    if rms3d >= 0.06 {
        fails.push(format!("3d rms {rms3d:.4} >= 0.06"));
    }
    if fix_delta < -5.0 {
        fails.push(format!("fix-rate drop {fix_delta:+.2}% < -5%"));
    }
    if missing > 150 {
        fails.push(format!("missing {missing} > 150"));
    }
    assert!(fails.is_empty(), "official gates failed: {fails:?}");

    /* informational: epoch-set comparison vs the upstream replay oracle */
    let replay = read_pos(&data_dir().join("upstream_replay_oracle.pos"));
    let qn = rows
        .iter()
        .zip(replay.iter())
        .filter(|(a, b)| a.q != b.q)
        .count();
    eprintln!(
        "replay oracle: {} rows, positional Q mismatches {qn}",
        replay.len()
    );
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
