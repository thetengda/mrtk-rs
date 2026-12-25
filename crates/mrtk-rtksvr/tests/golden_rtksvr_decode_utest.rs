//! fidelity: rtksvrthread input-read + decoderaw closed loop on receiver-native
//! SBF replay. The first lane exercises the autonomous server thread; the
//! second keeps the byte-fragment decoder-state contract directly inspectable.

use mrtk_opt::types::PrcOpt;
use mrtk_rcv::{STRFMT_OEM3, STRFMT_SEPT, STRFMT_UBX};
use mrtk_rtksvr::svr::{RtkSvr, MAXOBSBUF};
use mrtk_stream::stream::STR_FILE;

fn sbf_fixture() -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mrtk-rcv/tests/data/sbfqzs_g5.sbf");
    std::fs::read(path).unwrap()
}

struct TimeGuard;
impl Drop for TimeGuard {
    fn drop(&mut self) {
        mrtk_core::time::timereset();
    }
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

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            loop {
                let ready = svr
                    .with_worker(|w| w.obs[0].n > 0 && w.obs[MAXOBSBUF].n > 0)
                    .unwrap_or(false);
                if ready {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "server thread did not decode rover/base epochs"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            svr.stop();

            assert_eq!(
                std::fs::read(&log).unwrap(),
                bytes,
                "input bytes mirrored to rover log stream"
            );
            assert!(svr.nmsg[0][0] >= 1, "rover observation counter advanced");
            assert!(svr.nmsg[1][0] >= 1, "base observation counter advanced");
            assert!(
                svr.stream.iter().all(|st| st.state == 0),
                "server-thread exit closes every stream"
            );
            assert!(
                svr.buff.iter().all(|b| b.is_empty())
                    && svr.pbuf.iter().all(|b| b.is_empty())
                    && svr.sbuf.iter().all(|b| b.is_empty()),
                "server-thread exit releases runtime byte buffers"
            );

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

            if svr.nmsg[0][0] > 1 {
                assert!(svr.obs[1].n > 0, "subsequent epoch uses next ring slot");
            }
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
            svr.prcopt.navsys = 0x7f;
            svr.format = [STRFMT_SEPT, 0, 0];
            svr.buff[0] = vec![0u8; 4096];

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
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_oem3_ionb_updates_nav_ionutc() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mrtk-rcv/tests/data/corpus/oem3/16");
    let bytes = std::fs::read(path).unwrap();

    let mut svr = RtkSvr::new();
    svr.format = [STRFMT_OEM3, 0, 0];
    svr.buff[0] = vec![0u8; 4096];
    svr.buff[0][..bytes.len()].copy_from_slice(&bytes);
    svr.nb[0] = bytes.len() as i32;
    svr.decoderaw(0);

    assert_eq!(svr.nmsg[0][2], 1, "ret=9 increments ion/utc counter");
    assert_eq!(svr.nav.ion_gps[0], 1.1175870895385742e-8);
    assert_eq!(svr.nav.ion_gps[4], 8.8064e4);

    let mut gated = RtkSvr::new();
    gated.format = [STRFMT_OEM3, 0, 0];
    gated.navsel = 2;
    gated.buff[0] = vec![0u8; 4096];
    gated.buff[0][..bytes.len()].copy_from_slice(&bytes);
    gated.nb[0] = bytes.len() as i32;
    gated.decoderaw(0);

    assert_eq!(gated.nmsg[0][2], 1);
    assert_eq!(gated.nav.ion_gps[0], 0.0, "non-selected nav input is gated");
}

#[test]
fn golden_rtksvr_ubx_sfrb_mirrors_ephemeris_and_sbas() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mrtk-rcv/tests/data/ubx_sfrb_first.ubx");
    let bytes = std::fs::read(path).unwrap();

    let _time_guard = TimeGuard;
    mrtk_core::time::timeset(mrtk_core::time::Gtime::gpst(1481, 108000.0).gpst2utc());
    let mut svr = RtkSvr::new();
    svr.format = [STRFMT_UBX, 0, 0];
    svr.buff[0] = vec![0u8; bytes.len()];
    svr.buff[0][..bytes.len()].copy_from_slice(&bytes);
    svr.nb[0] = bytes.len() as i32;
    svr.decoderaw(0);

    assert_eq!(
        svr.nmsg[0][3], 48,
        "ret=3 SBAS counter follows upstream events"
    );
    assert_eq!(svr.nav_eph[17].iode, 58, "GPS sat18 ephemeris transferred");
    assert_eq!(svr.nav_eph[17].iodc, 58);
    assert_eq!(
        svr.raw[0].sbs_prn, 137,
        "last SBAS frame mirrored to raw lane"
    );
    assert_eq!(svr.raw[0].sbs_week, 1481);
}
