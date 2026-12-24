//! golden: realtime dual-channel CLAS replay oracle substrate.
//! Fixture: the first 120 s of the upstream `rtkrcv_rt_clas_2ch` rover and
//! L6 channel time-tag streams. The upstream x10 oracle has 80 fixed epochs,
//! all carrying NMEA reference id 0243 in merge mode (both L6 transmit
//! patterns active) versus 0203 in the pinned single-channel run. A clean
//! upstream x2 control produces the same 114-row GGA/fixed-nsat oracle; the
//! Rust lane uses x2 because x10 wall-clock input pacing is throughput-sensitive
//! in a debug build.

use mrtk_rtksvr::config::load_config_str;
use mrtk_rtksvr::svr::RtkSvr;

fn data_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas2ch")
}

fn work349() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream_replay/work349")
}

fn gga_rows(path: &std::path::Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("$GNGGA") || l.starts_with("$GPGGA"))
        .map(|l| l.trim().split(',').map(str::to_string).collect())
        .collect()
}

fn run_replay(merge: bool, out: &std::path::Path) -> Vec<Vec<String>> {
    let dir = data_dir();
    let template = std::fs::read_to_string(dir.join("rtkrcv_2ch.template.toml")).unwrap();
    let template = template.replace("::x10", "::x2");
    let mut text = template
        .replace("{{WORK349}}", work349().to_str().unwrap())
        .replace("{{FIXTURE}}", dir.to_str().unwrap())
        .replace("{{OUT}}", out.to_str().unwrap());
    if !merge {
        text = text.replace("l6_merge = 1", "l6_merge = 0");
    }
    let cfg = load_config_str(&text, true).unwrap();
    let mut svr = RtkSvr::new();
    svr.start_with_config(&cfg).unwrap();
    let target_rows = gga_rows(&data_dir().join("upstream_merge_x10.nmea")).len();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(85);
    loop {
        let n = gga_rows(out).len();
        if n >= target_rows || std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    svr.stop();
    gga_rows(out)
}

fn upstream_merge_fixed_nsats() -> Vec<i32> {
    gga_rows(&data_dir().join("upstream_merge_x10.nmea"))
        .iter()
        .filter(|r| r.get(6).is_some_and(|q| q == "4"))
        .map(|r| r[7].parse::<i32>().unwrap())
        .collect()
}

fn temp_out(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "mrtk-rs-clas2ch-{}-{}-{}.nmea",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn clas2ch_merge_fixed_epochs_use_both_upstream_channel_refids() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let out = temp_out("merge");
            let rows = run_replay(true, &out);
            let fixed: Vec<_> = rows
                .iter()
                .filter(|r| r.get(6).is_some_and(|q| q == "4"))
                .collect();
            assert!(
                fixed.len() >= 40,
                "dual-channel replay reaches upstream fixed-operation regime: {}",
                fixed.len()
            );
            let bad: Vec<_> = fixed
                .iter()
                .filter(|r| r.get(14).and_then(|f| f.split('*').next()) != Some("0243"))
                .map(|r| (r[1].clone(), r[14].clone()))
                .collect();
            assert!(
                bad.is_empty(),
                "merge fixed epochs must carry both channel refids as upstream (0243): {:?}",
                &bad[..bad.len().min(8)]
            );
            let expected = upstream_merge_fixed_nsats();
            let got: Vec<i32> = fixed.iter().map(|r| r[7].parse::<i32>().unwrap()).collect();
            let first_diff = got
                .iter()
                .zip(expected.iter())
                .enumerate()
                .find(|(_, (g, e))| g != e)
                .map(|(i, (g, e))| format!("index{} rust{} upstream{}", i, g, e));
            assert_eq!(
                got.len(),
                expected.len(),
                "fixed epoch count must match the upstream merge oracle (first diff {:?}); got {:?}",
                first_diff,
                got
            );
            assert_eq!(
                got, expected,
                "merge fixed nsat sequence is the upstream measurement-merge discriminator"
            );
            let _ = std::fs::remove_file(out);
        })
        .unwrap()
        .join()
        .unwrap();
}
