//! fidelity: rtkrcv TOML configuration -> rcvopts/sysopts -> rtksvrstart.
//! The realtime lane uses the same real MALIB compact fixture and upstream
//! oracle as the positioning test, but all stream/processing choices come
//! from the TOML file rather than hand-assembled server fields.

use mrtk_core::time::timereset;
use mrtk_rtksvr::config::{load_config_file, load_config_str};
use mrtk_rtksvr::svr::RtkSvr;

/* start_with_config mirrors upstream's process-global BDS-2 PRN table. The two
 * tests in this binary run concurrently by default, so serialize them rather
 * than letting an unrelated config start reset the table mid-assertion. */
static CONFIG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn config_test_lock() -> std::sync::MutexGuard<'static, ()> {
    CONFIG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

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
            let _guard = config_test_lock();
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
bds2_sats = ["C09", "C10"]
bds_geo_sats = ["C59", "C60"]
signals = ["G1C", "G2W", "R1C", "R2C", "E1C", "E5Q", "J1C", "J5Q"]

[ambiguity_resolution]
bds3_igso_sats = ["C38", "C39"]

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
            assert!(
                mrtk_nav::bds::is_bds2prn(9) && mrtk_nav::bds::is_bds2prn(10),
                "start_with_config applies configured BDS-2 PRNs"
            );
            assert!(
                !mrtk_nav::bds::is_bds2prn(7) && !mrtk_nav::bds::is_bds2prn(8),
                "PRN<=18 is not implicitly BDS-2 after the 2026 reassignment"
            );
            assert!(
                mrtk_nav::bds::is_bds3igso(38)
                    && mrtk_nav::bds::is_bds3igso(39)
                    && !mrtk_nav::bds::is_bds3igso(6),
                "start_with_config applies configured BDS-3 IGSO list"
            );
            assert!(
                mrtk_nav::bds::is_bdsgeo(59)
                    && mrtk_nav::bds::is_bdsgeo(60)
                    && !mrtk_nav::bds::is_bdsgeo(1),
                "start_with_config applies configured BDS GEO list"
            );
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
            mrtk_nav::bds::set_bds2prn(None);
            mrtk_nav::bds::set_bds3igso(None);
            mrtk_nav::bds::set_bdsgeo(None);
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
                let want: Vec<&str> = refr.iter().map(String::as_str).collect();
                assert_eq!(
                    f, want,
                    "epoch {i} complete displayed solution-field parity"
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn output_stream_formats_override_solution_posf_before_start() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let _guard = config_test_lock();
            let cfg = load_config_str(
                r##"
[streams.input.rover]
type = "off"

[streams.input.base]
type = "off"

[streams.input.correction]
type = "off"

[streams.output.stream1]
format = "nmea"

[streams.output.stream2]
format = "llh"
"##,
                true,
            )
            .unwrap();
            let mut svr = RtkSvr::new();
            svr.start_with_config(&cfg).unwrap();
            assert_eq!(
                svr.with_worker(|w| [w.solopt[0].posf, w.solopt[1].posf])
                    .unwrap(),
                [3, 0]
            );
            svr.stop();
        })
        .unwrap()
        .join()
        .unwrap();
}
