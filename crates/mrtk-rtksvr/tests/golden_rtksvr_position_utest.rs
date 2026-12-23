//! fidelity: rtksvrthread rover-epoch -> rtkpos(PMODE_SINGLE) -> writesol.
//! The 25 KiB fixture is a real MALIB SBF reduction: the nearest-to-epoch decoded
//! navigation block available in the recording for every satellite,
//! followed by eight real MeasEpoch frames. Navigation blocks are placed first
//! so the compact fixture tests the positioning pipeline rather than the
//! hour-scale ephemeris acquisition timing of the original recording.

use mrtk_core::coord::ecef2pos;
use mrtk_core::time::{timereset, timeset, Gtime};
use mrtk_opt::types::PrcOpt;
use mrtk_rcv::STRFMT_SEPT;
use mrtk_rtksvr::svr::RtkSvr;
use mrtk_stream::stream::{tickget, STR_FILE};

fn fixture() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/malib_sbf_posseed.sbf")
}

fn malib_prcopt() -> PrcOpt {
    let mut prcopt = PrcOpt::default();
    /* upstream conf/malib/rtkrcv.toml constellation and signal selection;
    dual-frequency is the ionosphere lane exercised by this first SPP closure */
    prcopt.navsys = 0x1d;
    prcopt.ionoopt = 3;
    prcopt.elmin = 10.0f64.to_radians();
    let (sigcfg, _) = mrtk_io::sigplan::sigcfg_from_signals(&[
        "G1C", "G2W", "R1C", "R2C", "E1C", "E5Q", "J1C", "J5Q",
    ])
    .unwrap();
    prcopt.sigcfg = sigcfg;
    prcopt.sigcfg_set = 1;
    prcopt
}

fn llh(rr: &[f64; 6]) -> [f64; 3] {
    ecef2pos(&rr[..3].try_into().unwrap())
}

fn upstream_if_reference() -> Vec<[f64; 4]> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/malib_sbf_posseed_upstream_if.pos");
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with('%') && !line.trim().is_empty())
        .map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            [
                f[2].parse().unwrap(),
                f[3].parse().unwrap(),
                f[4].parse().unwrap(),
                f[6].parse().unwrap(),
            ]
        })
        .collect()
}

#[test]
fn golden_rtksvr_spp_writesol_closed_loop() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = std::fs::read(fixture()).unwrap();

            /* Deterministic offline lane: all fixture bytes are decoded before
            scheduling, so every rover epoch must produce one SPP solution. */
            timeset(Gtime::gpst(2328, 385200.0).gpst2utc());
            let mut svr = RtkSvr::new();
            svr.prcopt = malib_prcopt();
            svr.configure_raw_signal_options(0);
            svr.format = [STRFMT_SEPT, 0, 0];
            svr.cycle = 1000;
            svr.buff[0] = vec![0u8; bytes.len()];
            svr.buff[0][..bytes.len()].copy_from_slice(&bytes);
            svr.nb[0] = bytes.len() as i32;
            let fobs = svr.decoderaw(0);
            assert_eq!(fobs, 8, "fixture carries eight rover epochs");
            let epoch0 = svr.merged_epoch(0);
            assert_eq!(epoch0.n, 26, "Galileo rows survive the realtime sigplan");
            for d in epoch0.data.iter().take(epoch0.n) {
                match d.sat {
                    26 => assert_eq!(d.code[1], 20, "GPS prefers configured G2W"),
                    40 => assert_eq!(d.code[1], 14, "GLONASS prefers configured R2C"),
                    61 => assert_eq!(d.code[1], 25, "Galileo prefers configured E5Q"),
                    97 => assert_eq!(d.code[1], 25, "QZSS prefers configured J5Q"),
                    _ => {}
                }
            }
            let outage = svr.process_positioning([fobs, 0, 0], tickget());
            assert_eq!(outage, 0, "long-cycle offline lane drops no epoch");
            assert_eq!(svr.nsol, 8, "one solution per rover epoch");
            assert!(
                (0..svr.nsol as usize).all(|i| svr.solbuf[i].stat == 5),
                "all realtime epochs are SOLQ_SINGLE"
            );
            assert!(
                (0..svr.nsol as usize).all(|i| svr.solbuf[i].ns >= 14),
                "multi-constellation decoded ephemerides are consumed"
            );
            let first = llh(&svr.solbuf[0].rr);
            assert!(
                (first[0].to_degrees() - 36.0687).abs() < 2.0e-4
                    && (first[1].to_degrees() - 140.12835).abs() < 2.0e-4
                    && (80.0..170.0).contains(&first[2]),
                "SPP position is in the MALIB receiver neighborhood: {:?}",
                first
            );
            let base = svr.solbuf[2].rr;
            assert!(
                (2..svr.nsol as usize).all(|i| {
                    let r = svr.solbuf[i].rr;
                    (r[0] - base[0]).abs() < 2.0
                        && (r[1] - base[1]).abs() < 2.0
                        && (r[2] - base[2]).abs() < 2.0
                }),
                "stationary receiver solutions remain epoch-to-epoch coherent"
            );
            /* Upstream MRTKLIB rtkrcv oracle on the same compact stream and
            signal selection. The first lane is close but not yet bit-parity:
            horizontal residual is dominated by the remaining SPP measurement
            model/sigplan differences and is ledgered as an explicit exception. */
            let reference = upstream_if_reference();
            assert_eq!(reference.len(), 8);
            for (i, refr) in reference.iter().enumerate() {
                let got = llh(&svr.solbuf[i].rr);
                assert_eq!(svr.solbuf[i].ns as f64, refr[3], "epoch {i} ns");
                assert!(
                    (got[0].to_degrees() - refr[0]).abs() < 2.0e-5
                        && (got[1].to_degrees() - refr[1]).abs() < 2.0e-5
                        && (got[2] - refr[2]).abs() < 1.0,
                    "epoch {i} against upstream rtkrcv oracle: got {:?}, reference {:?}",
                    got,
                    refr
                );
            }
            timereset();

            /* Autonomous server lane: input file -> server thread -> stream3
            solution file. No manual decoder pump is involved. */
            let dir = std::env::temp_dir().join(format!(
                "rtksvr_position_test_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let input = dir.join("rover.sbf");
            let output = dir.join("solution.pos");
            std::fs::write(&input, &bytes).unwrap();

            timeset(Gtime::gpst(2328, 385200.0).gpst2utc());
            let mut live = RtkSvr::new();
            let prcopt = malib_prcopt();
            let mut strs = [0i32; 8];
            let mut paths: [String; 8] = std::array::from_fn(|_| String::new());
            strs[0] = STR_FILE;
            strs[3] = STR_FILE;
            paths[0] = input.to_string_lossy().to_string();
            paths[3] = output.to_string_lossy().to_string();
            live.start(
                20,
                8192,
                &strs,
                &paths,
                &[STRFMT_SEPT, 0, 0],
                0,
                0,
                0,
                &[0.0; 3],
                &prcopt,
            )
            .expect("start realtime server");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                let ready = live.with_worker(|w| w.nsol >= 8).unwrap_or(false);
                if ready {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "server thread produced no SPP solution"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            live.stop();
            timereset();

            assert_eq!(
                live.nsol, 8,
                "terminal server state retains all rover solutions"
            );
            let text = std::fs::read_to_string(&output).unwrap();
            assert!(
                text.starts_with("% (lat/lon/height=WGS84/ellipsoidal"),
                "solution stream carries the LLH header"
            );
            let body: Vec<&str> = text
                .lines()
                .filter(|line| !line.starts_with('%') && !line.trim().is_empty())
                .collect();
            assert_eq!(
                body.len(),
                live.nsol as usize,
                "stream body lines correspond to saved solution epochs"
            );
            let first_fields: Vec<&str> = body[0].split_whitespace().collect();
            assert_eq!(first_fields[5], "5", "first streamed solution Q=single");
            assert!(
                first_fields[6].parse::<i32>().unwrap() >= 14,
                "streamed solution uses decoded multi-GNSS ephemerides"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
