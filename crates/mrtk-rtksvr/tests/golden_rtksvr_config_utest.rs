//! fidelity: rtkrcv TOML configuration -> rcvopts/sysopts -> rtksvrstart.
//! The realtime lane uses the same real MALIB compact fixture and upstream
//! oracle as the positioning test, but all stream/processing choices come
//! from the TOML file rather than hand-assembled server fields.

use mrtk_core::time::timereset;
use mrtk_rtksvr::config::{load_config_file, load_config_str};
use mrtk_rtksvr::svr::RtkSvr;

fn fixture() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/malib_sbf_posseed.sbf")
}

fn reference() -> Vec<Vec<String>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/malib_sbf_posseed_upstream_if.pos");
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with('%') && !line.trim().is_empty())
        .map(|line| line.split_whitespace().map(str::to_string).collect())
        .collect()
}

#[test]
fn golden_rtksvr_toml_config_start() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let dir = std::env::temp_dir().join(format!(
                "rtksvr_config_test_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let output = dir.join("solution.pos");
            let conf = dir.join("rtkrcv.toml");
            let text = format!(
                r##"
[positioning]
mode = "single"
frequency = "l1+2"
elevation_mask = 10.0
systems = ["GPS", "GLONASS", "Galileo", "QZSS"]
signals = ["G1C", "G2W", "R1C", "R2C", "E1C", "E5Q", "J1C", "J5Q"]

[positioning.atmosphere]
ionosphere = "dual-freq"
troposphere = "off"

[server]
cycle_ms = 20
buffer_size = 8192

[streams.input.rover]
type = "file"
path = "{}::T::x100"
format = "sbf"

[streams.input.base]
type = "off"
path = ""
format = "rtcm3"

[streams.input.correction]
type = "off"
path = ""
format = "sp3"

[streams.output.stream1]
type = "file"
path = "{}"
format = "llh"

[streams.output.stream2]
type = "off"
path = ""
format = "llh"
"##,
                fixture().display(),
                output.display()
            );
            std::fs::write(&conf, &text).unwrap();
            let cfg = load_config_file(&conf).unwrap();
            assert_eq!(cfg.sys.prcopt.mode, 0, "TOML mode maps to PMODE_SINGLE");
            assert_eq!(cfg.sys.prcopt.navsys, 0x1d, "systems list maps to navsys");
            assert_eq!(cfg.sys.prcopt.ionoopt, 3, "dual-freq maps to IONOOPT_IFLC");
            assert_eq!(
                cfg.sys.prcopt.tropopt, 0,
                "troposphere off maps to TROPOPT_OFF"
            );
            assert!(
                (cfg.sys.prcopt.elmin - 10.0f64.to_radians()).abs() < 1e-12,
                "elevation mask is finalized from degrees"
            );
            assert_eq!(cfg.sys.prcopt.sigcfg_set, 1, "signals produce sigcfg");
            assert_eq!(cfg.rcv.svrcycle, 20);
            assert_eq!(cfg.rcv.buffsize, 8192);
            assert_eq!(cfg.rcv.strtype[0], mrtk_stream::stream::STR_FILE);
            assert_eq!(cfg.rcv.strtype[3], mrtk_stream::stream::STR_FILE);
            assert_eq!(cfg.rcv.strfmt[0], mrtk_rcv::STRFMT_SEPT);

            /* The same loader must accept a string exactly as rtkrcv's reload
            command does; file loading above proves extension dispatch. */
            let cfg = load_config_str(&text, true).unwrap();
            let mut svr = RtkSvr::new();
            svr.start_with_config(&cfg)
                .expect("start configured server");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
            loop {
                if svr.with_worker(|w| w.nsol >= 8).unwrap_or(false) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "configured server produced no solutions"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            svr.stop();
            timereset();
            assert_eq!(svr.nsol, 8, "time-tagged replay produced every rover epoch");

            let body: Vec<String> = std::fs::read_to_string(&output)
                .unwrap()
                .lines()
                .filter(|line| !line.starts_with('%') && !line.trim().is_empty())
                .map(str::to_string)
                .collect();
            assert_eq!(
                body.len(),
                8,
                "configured output stream carries every solution"
            );
            for (i, (line, refr)) in body.iter().zip(reference().iter()).enumerate() {
                let f: Vec<&str> = line.split_whitespace().collect();
                let llh = [
                    f[2].parse::<f64>().unwrap(),
                    f[3].parse::<f64>().unwrap(),
                    f[4].parse::<f64>().unwrap(),
                ];
                let refr_llh = [
                    refr[2].parse::<f64>().unwrap(),
                    refr[3].parse::<f64>().unwrap(),
                    refr[4].parse::<f64>().unwrap(),
                ];
                assert_eq!(f[0], refr[0], "epoch {i} output date");
                assert_eq!(f[1], refr[1], "epoch {i} output time");
                assert_eq!(f[6], refr[6], "epoch {i} ns");
                assert!(
                    (llh[0] - refr_llh[0]).abs() < 3.0e-7
                        && (llh[1] - refr_llh[1]).abs() < 3.0e-7
                        && (llh[2] - refr_llh[2]).abs() < 0.1,
                    "epoch {i} against upstream oracle: got {:?}, reference {:?}",
                    llh,
                    refr_llh
                );
                for (c, (got, want)) in f[7..13].iter().zip(refr[7..13].iter()).enumerate() {
                    assert!(
                        (got.parse::<f64>().unwrap() - want.parse::<f64>().unwrap()).abs() < 1.5e-4,
                        "epoch {i} covariance field {c}: got {got}, reference {want}"
                    );
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
