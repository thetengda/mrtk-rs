//! fidelity: rtksvrthread input-read + decoderaw minimal closed loop on a
//! receiver-native SBF replay. This is the decode-dispatch substrate of
//! upstream rtkrcv file replay, before positioning/output scheduling.

use mrtk_opt::types::PrcOpt;
use mrtk_rcv::STRFMT_SEPT;
use mrtk_rtksvr::svr::RtkSvr;
use mrtk_stream::stream::STR_FILE;

fn sbf_fixture() -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mrtk-rcv/tests/data/sbfqzs_g5.sbf");
    std::fs::read(path).unwrap()
}

#[test]
fn golden_rtksvr_file_input_decode_obs_ring() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = sbf_fixture();
            let dir = std::env::temp_dir().join(format!(
                "rtksvr_decode_test_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let input = dir.join("rover.sbf");
            let base_input = dir.join("base.sbf");
            let log = dir.join("rover.log");
            std::fs::write(&input, &bytes).unwrap();
            std::fs::write(&base_input, &bytes).unwrap();

            let mut svr = RtkSvr::new();
            let mut prcopt = PrcOpt::default();
            prcopt.navsys = 0x7f;
            let mut strs = [0i32; 8];
            let mut paths: [String; 8] = std::array::from_fn(|_| String::new());
            let formats = [STRFMT_SEPT, STRFMT_SEPT, 0];
            strs[0] = STR_FILE;
            strs[1] = STR_FILE;
            strs[5] = STR_FILE;
            paths[0] = input.to_string_lossy().to_string();
            paths[1] = base_input.to_string_lossy().to_string();
            paths[5] = log.to_string_lossy().to_string();
            svr.start(
                1, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
            )
            .expect("start");

            let reads = svr.read_inputs();
            assert_eq!(reads[0] as usize, bytes.len(), "rover file drained");
            assert_eq!(reads[1] as usize, bytes.len(), "base file drained");
            assert_eq!(svr.nb[0] as usize, bytes.len(), "rover decode byte count");
            assert_eq!(svr.nb[1] as usize, bytes.len(), "base decode byte count");
            assert_eq!(
                std::fs::read(&log).unwrap(),
                bytes,
                "input bytes mirrored to rover log stream"
            );

            let fobs = svr.decoderaw(0);
            let fobs_base = svr.decoderaw(1);
            assert!(fobs >= 1, "at least one rover observation epoch decoded");
            assert!(
                fobs_base >= 1,
                "at least one base observation epoch decoded"
            );
            assert_eq!(svr.nb[0], 0, "decoder consumes the rover byte queue");
            assert_eq!(svr.nb[1], 0, "decoder consumes the base byte queue");
            assert!(svr.nmsg[0][0] >= 1, "observation message counter advanced");

            let first = &svr.obs[0];
            assert!(first.n > 0, "first ring epoch populated");
            assert!(first.n <= 64, "ring epoch bounded by MAXOBS");
            assert!(
                first.data[..first.n].iter().all(|d| d.rcv == 1),
                "rover rows stamped rcv=1"
            );
            assert!(
                first.data[..first.n].iter().all(|d| d.sat > 0),
                "rows carry valid satellite numbers"
            );
            assert!(
                first.data[..first.n]
                    .iter()
                    .any(|d| d.p.iter().any(|x| *x != 0.0)),
                "pseudorange observables present"
            );
            assert!(
                first.data[..first.n]
                    .iter()
                    .any(|d| d.l.iter().any(|x| *x != 0.0)),
                "carrier observables present"
            );
            assert!(
                first.data[..first.n].windows(2).all(|w| {
                    w[0].rcv < w[1].rcv || (w[0].rcv == w[1].rcv && w[0].sat <= w[1].sat)
                }),
                "same-receiver rows sorted by satellite"
            );
            assert!(
                svr.rover_time().sec > 0,
                "decoder advances rover receiver time"
            );

            let merged = svr.merged_epoch(0);
            assert!(
                merged.data[..merged.n].iter().any(|d| d.rcv == 1),
                "merged working epoch carries rover rows"
            );
            assert!(
                merged.data[..merged.n].iter().any(|d| d.rcv == 2),
                "merged working epoch carries newest base rows"
            );
            assert!(
                merged.data[..merged.n]
                    .iter()
                    .all(|d| d.rcv == 1 || d.rcv == 2),
                "merged rows carry receiver indices"
            );

            if fobs > 1 {
                let second = &svr.obs[1];
                assert!(second.n > 0, "subsequent epoch uses next ring slot");
            }
            svr.stop();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_decoder_state_survives_partial_reads() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = sbf_fixture();
            let split = bytes.len() / 2;
            let mut svr = RtkSvr::new();
            let mut prcopt = PrcOpt::default();
            prcopt.navsys = 0x7f;
            let strs = [0i32; 8];
            let paths: [String; 8] = std::array::from_fn(|_| String::new());
            let formats = [STRFMT_SEPT, 0, 0];
            svr.start(
                1, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
            )
            .expect("start");

            svr.buff[0][..split].copy_from_slice(&bytes[..split]);
            svr.nb[0] = split as i32;
            let first = svr.decoderaw(0);
            svr.buff[0][..bytes.len() - split].copy_from_slice(&bytes[split..]);
            svr.nb[0] = (bytes.len() - split) as i32;
            let second = svr.decoderaw(0);
            assert!(
                first + second >= 1,
                "decoder state resumes across fragmented input reads"
            );
            assert!(svr.obs[0].n > 0, "fragmented epoch reaches obs ring");
            svr.stop();
        })
        .unwrap()
        .join()
        .unwrap();
}
