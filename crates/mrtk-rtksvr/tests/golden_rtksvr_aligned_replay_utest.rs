//! golden: aligned realtime raw rover + CLAS multi-stream replay.
//! Fixture: day-349 NetR9 BINEX rover and raw L6 CLAS stream, both clipped to
//! the same 2019-12-15 01:35:00 replay start. The upstream oracle is the
//! causal 122-epoch prefix of upstream `mrtk run` at x10. Upstream x2 produces
//! the same Q/ns transitions and sub-mm positions; the Rust oracle lane uses x2
//! because debug-build throughput otherwise changes wall-clock replay pacing.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;

fn data_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/replay349")
}

fn work349() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work349")
}

#[derive(Clone, Debug)]
struct Row {
    tow: f64,
    lat: f64,
    lon: f64,
    h: f64,
    q: i32,
    ns: i32,
}

fn gpst_tow(y: i64, m: i64, d: i64, hh: f64, mm: f64, ss: f64) -> f64 {
    /* days-from-civil; 1970-01-04 was Sunday, so (days+4)%7 is Sunday=0 */
    let yy = if m <= 2 { y - 1 } else { y };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let dow = (days + 4).rem_euclid(7);
    (dow * 86400) as f64 + hh * 3600.0 + mm * 60.0 + ss
}

fn rows(path: &std::path::Path) -> Vec<Row> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 7 {
                return None;
            }
            let tow = if f[0].contains('/') {
                /* Rust's current LLH lane writes GPST calendar time; the
                upstream oracle writes GPST week/TOW. Convert the calendar form
                here until the output-format lane itself is ported. */
                let date: Vec<i64> = f[0].split('/').filter_map(|v| v.parse().ok()).collect();
                let hms: Vec<f64> = f[1].split(':').filter_map(|v| v.parse().ok()).collect();
                if date.len() != 3 || hms.len() != 3 {
                    return None;
                }
                let tow = gpst_tow(date[0], date[1], date[2], hms[0], hms[1], hms[2]);
                tow
            } else {
                f[1].parse().ok()?
            };
            Some(Row {
                tow,
                lat: f[2].parse().ok()?,
                lon: f[3].parse().ok()?,
                h: f[4].parse().ok()?,
                q: f[5].parse().ok()?,
                ns: f[6].parse().ok()?,
            })
        })
        .collect()
}

#[test]
fn golden_rtksvr_aligned_raw_clas_replay() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let dir = data_dir();
            let out = std::env::temp_dir().join(format!(
                "mrtk-rs-replay349-{}-{}.pos",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let template =
                std::fs::read_to_string(dir.join("conf349_aligned.template.toml")).unwrap();
            let template = template.replace("::x10", "::x2");
            let text = template
                .replace("{{WORK349}}", work349().to_str().unwrap())
                .replace("{{FIXTURE}}", dir.to_str().unwrap())
                .replace("{{OUT}}", out.to_str().unwrap());
            let cfg = load_config_str(&text, true).unwrap();
            let mut svr = RtkSvr::new();
            svr.start_with_config(&cfg).unwrap();

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
            loop {
                let n = rows(&out).len();
                if n >= 122 || std::time::Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            svr.stop();

            let got = rows(&out);
            let oracle = rows(&dir.join("upstream_x10_oracle.pos"));
            assert_eq!(got.len(), 122, "all aligned replay epochs produce rows");
            assert_eq!(oracle.len(), 122);
            let mut max_qseq = Vec::new();
            let mut max3d = 0.0f64;
            let mut worst = (0.0, 0.0, 0, 0);
            for (g, o) in got.iter().zip(oracle.iter()) {
                assert_eq!(g.tow, o.tow, "epoch ordering");
                if (g.q, g.ns) != (o.q, o.ns) {
                    max_qseq.push((g.tow, (g.q, g.ns), (o.q, o.ns)));
                }
                let dn = (g.lat - o.lat).to_radians() * 6_370_000.0;
                let de = (g.lon - o.lon).to_radians() * 6_370_000.0 * o.lat.to_radians().cos();
                let du = g.h - o.h;
                let d3 = (dn * dn + de * de + du * du).sqrt();
                if d3 > max3d {
                    max3d = d3;
                    worst = (g.tow, d3, g.q, o.q);
                }
            }
            assert!(
                max_qseq.is_empty(),
                "solution status/ns sequence differs from upstream: {:?}",
                &max_qseq[..max_qseq.len().min(8)]
            );
            assert!(
                max3d < 0.001,
                "position within upstream x2/x10 sub-mm replay envelope; worst {:?}",
                worst
            );
            eprintln!("aligned replay max3d={:.6} worst={:?}", max3d, worst);
            let _ = std::fs::remove_file(out);
        })
        .unwrap()
        .join()
        .unwrap();
}
