//! fidelity: rtksvr MADOCA L6D ret16 redirection. Receiver-container L6 frames
//! are routed by PRN into the per-PRN iono decoder; completed regions are copied
//! into nav.pppiono exactly as upstream rtksvrthread does.

use mrtk_core::time::Gtime;
use mrtk_rtksvr::svr::RtkSvr;

fn fixture() -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/l6route_iono.sbf"),
    )
    .unwrap()
}

#[test]
fn golden_rtksvr_madoca_iono_start_allocation_contract() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let strs = [0i32; 8];
            let paths: [String; 8] = std::array::from_fn(|_| String::new());
            for (correction, ionocorr, ionoopt, expect) in [
                (3, 1, 4, true),
                (3, 0, 4, false),
                (3, 1, 1, false),
                (0, 1, 4, false),
            ] {
                let mut svr = RtkSvr::new();
                let mut prcopt = mrtk_opt::types::PrcOpt::default();
                prcopt.correction = correction;
                prcopt.ionocorr = ionocorr;
                prcopt.ionoopt = ionoopt;
                svr.start(10, 4096, &strs, &paths, &[0, 0, 0], 0, 0, 0, &[0.0; 3], &prcopt)
                    .expect("start");
                let allocated = svr
                    .with_worker(|w| w.mdciono.is_some() && w.nav.pppiono.is_some())
                    .expect("live worker");
                assert_eq!(
                    allocated, expect,
                    "MADOCA allocation correction={correction} ionocorr={ionocorr} ionoopt={ionoopt}"
                );
                svr.stop();
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_madoca_iono_restart_drops_state() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let strs = [0i32; 8];
            let paths: [String; 8] = std::array::from_fn(|_| String::new());
            let mut prcopt = mrtk_opt::types::PrcOpt::default();
            prcopt.correction = 3;
            prcopt.ionocorr = 1;
            prcopt.ionoopt = 4;
            let mut svr = RtkSvr::new();
            svr.start(
                10,
                4096,
                &strs,
                &paths,
                &[0, 0, 0],
                0,
                0,
                0,
                &[0.0; 3],
                &prcopt,
            )
            .expect("first start");
            svr.stop();
            svr.nav.pppiono.as_mut().unwrap().valid = true;
            svr.mdciono.as_mut().unwrap()[0].time.sec = 123;

            svr.start(
                10,
                4096,
                &strs,
                &paths,
                &[0, 0, 0],
                0,
                0,
                0,
                &[0.0; 3],
                &prcopt,
            )
            .expect("restart");
            let fresh = svr
                .with_worker(|w| {
                    !w.nav.pppiono.as_ref().unwrap().valid
                        && w.mdciono.as_ref().unwrap()[0].time.sec == 0
                })
                .expect("live worker");
            assert!(fresh, "restart drops stale MADOCA decoder/store state");
            svr.stop();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_sbf_madoca_l6d_ret16_region_store() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture();
            let mut svr = RtkSvr::new();
            svr.prcopt.correction = 3; // CORR_QZS_MADOCA
            svr.prcopt.ionocorr = 1;
            svr.prcopt.ionoopt = 4; // IONOOPT_EST
            svr.format = [0, 0, mrtk_rcv::STRFMT_SEPT];
            /* first L6 block in the fixture: week 2426, TOW 35970 s. The
            correction-only stream has no rover epoch, so upstream anchors the
            lazy GPST week from raw[0].time. */
            svr.raw[0].time = Gtime::gpst(2426, 35970.0);
            svr.rtcm[0].time = svr.raw[0].time;
            svr.init_madoca_iono();
            svr.buff[2] = vec![0u8; bytes.len().max(8192)];
            svr.buff[2][..bytes.len()].copy_from_slice(&bytes);
            svr.nb[2] = bytes.len() as i32;

            assert_eq!(
                svr.decoderaw(2),
                0,
                "MADOCA correction-only container emits no rover epoch"
            );

            let pppiono = svr.nav.pppiono.as_ref().expect("pppiono store");
            let mut rids = pppiono
                .re
                .iter()
                .enumerate()
                .filter_map(|(rid, re)| re.as_ref().map(|_| rid as i32))
                .collect::<Vec<_>>();
            rids.sort_unstable();
            assert_eq!(
                rids,
                vec![1, 3, 4],
                "coverage Region IDs are routed to their upstream pppiono slots"
            );
            let region = pppiono
                .re
                .iter()
                .flatten()
                .find(|re| re.rvalid)
                .expect("completed L6D iono region redirected into nav.pppiono");
            assert!(
                region.area.iter().any(|area| area.avalid),
                "stored region carries at least one valid correction area"
            );
            assert!(
                region
                    .area
                    .iter()
                    .flat_map(|area| area.sat.iter())
                    .any(|sat| sat.t0_time != 0),
                "stored region carries satellite STEC correction timestamps"
            );
            let md = svr.mdciono.as_ref().expect("MADOCA decoder slots");
            assert!(
                md[0].time.sec != 0,
                "lazy GPST week anchor initialized from rover time"
            );
            assert_eq!(
                md[0].re.rvalid, 0,
                "copied decoder region is invalidated upstream-style after pppiono store"
            );
            assert!(
                md[0]
                    .re
                    .area
                    .iter()
                    .all(|area| area.avalid == 0 && area.sat.iter().all(|sat| sat.t0.sec == 0)),
                "post-copy invalidation clears area validity and satellite correction times"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
