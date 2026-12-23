//! fidelity: rtksvr decoderaw CLAS correction-arrival lane. Raw STRFMT_CLAS
//! bytes feed the two-channel CSSR machine using rover time as the GPS week
//! reference; when decoded L6 time runs more than 60 s ahead of the rover,
//! unconsumed bytes stay queued exactly as upstream decoderaw does.

use mrtk_core::time::Gtime;
use mrtk_rcv::STRFMT_CLAS;
use mrtk_rtksvr::svr::RtkSvr;

fn l6_fixture() -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas_l6_first5.l6"),
    )
    .unwrap()
}

fn prepare(bytes: &[u8]) -> Box<RtkSvr> {
    let mut svr = RtkSvr::new();
    svr.prcopt.mode = 9; // PMODE_PPP_RTK
    svr.format = [0, 0, STRFMT_CLAS];
    // 2019239Q starts at GPS week 2068, tow 230400 s
    let rover_time = Gtime::gpst(2068, 230400.0);
    svr.raw[0].time = rover_time;
    svr.rtcm[0].time = rover_time;
    svr.init_clas();
    svr.buff[2] = vec![0u8; 4096];
    svr.buff[2][..bytes.len()].copy_from_slice(bytes);
    svr.nb[2] = bytes.len() as i32;
    svr
}

#[test]
fn golden_rtksvr_clas_correction_arrival_decode() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = l6_fixture();
            let mut svr = prepare(&bytes);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction stream emits no rover epochs"
            );
            assert_eq!(svr.nb[2], 0, "in-window correction bytes consumed");

            // inpstr3 (index 2) is upstream channel 0
            let ch = &svr.clas.as_ref().expect("clas state")[0];
            assert_eq!(ch.nmsg[1], 1, "mask subtype decoded");
            assert_eq!(ch.nmsg[2], 1, "orbit subtype decoded");
            assert_eq!(ch.nmsg[3], 1, "clock subtype decoded");
            assert_eq!(ch.nmsg[4], 1, "code-bias subtype decoded");
            assert_eq!(ch.nmsg[11], 1, "combined-correction subtype decoded");
            assert!(
                ch.bank.orbits.iter().any(|e| e.in_use),
                "orbit correction persisted in channel bank"
            );
            assert!(
                ch.bank.clocks.iter().any(|e| e.in_use),
                "clock correction persisted in channel bank"
            );
            assert!(
                ch.bank.bias.iter().any(|e| e.in_use),
                "bias correction persisted in channel bank"
            );
            assert!(
                ch.bank.trop.iter().any(|e| e.in_use),
                "atmospheric correction persisted in channel bank"
            );
            assert_eq!(ch.l6.time, 1_566_921_600.0);
            let corr_net2 = mrtk_clas::corr::bank_get_close_realtime(&ch.bank, ch.l6.time, 2, true)
                .expect("realtime network-2 correction snapshot");
            assert_eq!(corr_net2.gridnum, 11);
            assert_eq!(
                corr_net2
                    .stec
                    .iter()
                    .take(11)
                    .map(|g| g.data.len())
                    .sum::<usize>(),
                110,
                "network-2 STEC grid entries assembled"
            );
            assert_eq!(
                corr_net2
                    .zwd
                    .iter()
                    .filter(|z| z.data.as_ref().map(|d| d.valid).unwrap_or(0) == 1)
                    .count(),
                11,
                "network-2 ZWD grid entries assembled"
            );

            let ch0 = &svr.nav_ssr_ch[..mrtk_rtksvr::svr::MAXSAT];
            assert_eq!(ch0.iter().filter(|s| s.update != 0).count(), 14);
            assert_eq!(ch0.iter().filter(|s| s.t0[0].sec != 0).count(), 14);
            assert_eq!(ch0.iter().filter(|s| s.t0[1].sec != 0).count(), 14);
            assert_eq!(ch0.iter().filter(|s| s.t0[4].sec != 0).count(), 13);
            let s14 = &ch0[13];
            assert_eq!(s14.t0[0].sec, 1_566_921_600);
            assert!((s14.deph[0] + 0.3104).abs() < 1e-12);
            assert!((s14.deph[1] - 0.6976).abs() < 1e-12);
            assert!((s14.deph[2] - 0.3968).abs() < 1e-12);
            assert!((s14.dclk[0] + 0.1536).abs() < 1e-12);
            assert!((s14.pbias[0] + 6.189).abs() < 1e-12);
            assert!(
                svr.nmsg[2][7] >= 1,
                "correction-epoch completion advanced upstream SSR counter"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_clas_rate_limit_preserves_unconsumed_tail() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = l6_fixture();
            let mut svr = prepare(&bytes[..250]);
            assert_eq!(svr.decoderaw(2), 0);
            let ch0time = svr.clas.as_ref().unwrap()[0].l6.time;
            assert_eq!(ch0time, 1_566_921_600.0);
            let nmsg11_first = svr.clas.as_ref().unwrap()[0].nmsg[11];

            // move the rover 100 s behind decoded L6 time: upstream leaves the
            // entire next chunk queued rather than overwriting young bank rows
            let late_rover_time = Gtime::gpst(2068, 230300.0);
            svr.raw[0].time = late_rover_time;
            svr.rtcm[0].time = late_rover_time;
            let next = &bytes[250..500];
            svr.buff[2][..next.len()].copy_from_slice(next);
            svr.nb[2] = next.len() as i32;
            svr.decoderaw(2);
            assert_eq!(
                svr.nb[2],
                next.len() as i32,
                "60 s rate-limit leaves the correction chunk unconsumed"
            );
            assert_eq!(
                svr.clas.as_ref().unwrap()[0].nmsg[11],
                nmsg11_first,
                "no later correction subtype decoded while rate-limited"
            );
            assert_eq!(
                &svr.buff[2][..next.len()],
                next,
                "unconsumed tail remains byte-for-byte at buffer start"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
