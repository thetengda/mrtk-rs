//! fidelity: rtksvr container-stream CLAS L6 redirection. Receiver-native
//! UBX/SBF/DGS/QGC frames carry the 250-byte L6 frame; the server routes it
//! through the upstream PRN/pattern demux into the per-channel CSSR machine.

use mrtk_core::time::Gtime;
use mrtk_rtksvr::svr::RtkSvr;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/{name}")),
    )
    .unwrap()
}

fn prepare_container(bytes: &[u8], format: i32, l6mrg: i32, rover: Gtime) -> Box<RtkSvr> {
    let mut svr = RtkSvr::new();
    svr.prcopt.mode = 9; // PMODE_PPP_RTK
    svr.prcopt.l6mrg = l6mrg;
    svr.format = [0, 0, format];
    svr.raw[0].time = rover;
    svr.rtcm[0].time = rover;
    svr.init_clas();
    svr.buff[2] = vec![0u8; bytes.len().max(8192)];
    svr.buff[2][..bytes.len()].copy_from_slice(bytes);
    svr.nb[2] = bytes.len() as i32;
    svr
}

#[test]
fn golden_rtksvr_container_l6_start_allocation_contract() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let strs = [0i32; 8];
            let paths: [String; 8] = std::array::from_fn(|_| String::new());
            for (format, mode, expect) in [
                (mrtk_rcv::STRFMT_SEPT, 9, true),
                (mrtk_rcv::STRFMT_SEPT, 0, false),
                (mrtk_rcv::STRFMT_CLAS, 0, true),
                (mrtk_rcv::STRFMT_RTCM3, 9, false),
            ] {
                let mut svr = RtkSvr::new();
                let mut prcopt = mrtk_opt::types::PrcOpt::default();
                prcopt.mode = mode;
                let formats = [0, 0, format];
                svr.start(
                    10, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
                )
                .expect("start");
                let allocated = svr.with_worker(|w| w.clas.is_some()).expect("live worker");
                assert_eq!(
                    allocated, expect,
                    "CLAS allocation format={format} mode={mode}"
                );
                svr.stop();
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_sbf_container_l6_redirect_single_channel() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture("l6route_mcla.sbf");
            let rover = Gtime::gpst(2440, 187170.0);
            let mut svr = prepare_container(&bytes, mrtk_rcv::STRFMT_SEPT, 0, rover);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction-only container emits no rover epoch"
            );

            let channels = svr.clas.as_ref().expect("CLAS channels");
            assert_eq!(
                channels[0].delivery, 199,
                "single-channel demux locks PRN 199"
            );
            assert_eq!(
                channels[1].delivery, 0,
                "single-channel lane leaves ch1 idle"
            );
            assert!(
                channels[0].l6.havebit > 0 && channels[0].nret10 > 0,
                "redirected SBF L6 frames assembled and decoded correction messages"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_ubx_container_l6_demux_dual_channel() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture("l6route_d9c.ubx");
            let rover = Gtime::gpst(2440, 301279.0);
            let mut svr = prepare_container(&bytes, mrtk_rcv::STRFMT_UBX, 1, rover);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction-only UBX container emits no rover epoch"
            );

            let channels = svr.clas.as_ref().expect("CLAS channels");
            assert_eq!(channels[0].delivery, 199, "pattern 0 locks ch0 to PRN 199");
            assert_eq!(channels[1].delivery, 194, "pattern 1 locks ch1 to PRN 194");
            assert!(
                channels[0].l6.havebit > 0
                    && channels[1].l6.havebit > 0
                    && channels[0].nret10 > 0
                    && channels[1].nret10 > 0,
                "both interleaved UBX L6 transmit patterns assembled and decoded"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_dgs_container_l6_redirect_single_channel() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture("l6route_ma10p.dgs");
            let rover = Gtime::gpst(2440, 187170.0);
            let mut svr = prepare_container(&bytes, mrtk_rcv::STRFMT_DGS, 0, rover);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction-only DGS container emits no rover epoch"
            );

            let channels = svr.clas.as_ref().expect("CLAS channels");
            assert_eq!(
                channels[0].delivery, 195,
                "DGS demux keeps the first active PRN 195"
            );
            assert!(
                channels[0].l6.havebit > 0 && channels[0].nret10 > 0,
                "redirected DGS L6 frames assembled and decoded correction messages"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_qgc_container_l6_redirect_single_channel() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture("qgc_l6_example.qgc");
            let rover = Gtime::gpst(2440, 187170.0);
            let mut svr = prepare_container(&bytes, mrtk_rcv::STRFMT_QGC, 0, rover);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction-only QGC container emits no rover epoch"
            );

            let channels = svr.clas.as_ref().expect("CLAS channels");
            assert_eq!(channels[0].delivery, 195, "QGC demux locks PRN 195");
            assert!(
                channels[0].l6.havebit > 0 && channels[0].nret10 > 0,
                "redirected QGC L6 frame assembled and decoded correction messages"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
