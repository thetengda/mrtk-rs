//! fidelity: rtksvr MADOCA L6E SSR ownership/update_ssr. Container-stream
//! ret15 and raw STRFMT_L6E ret10 corrections are copied into nav.ssr_ch[0]
//! only when correction ownership, iod consistency and broadcast-IODE matching
//! pass the upstream gates.

use mrtk_core::time::Gtime;
use mrtk_rtksvr::svr::RtkSvr;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/{name}")),
    )
    .unwrap()
}

fn prepare_input(bytes: &[u8], format: i32, rover: Gtime) -> Box<RtkSvr> {
    let mut svr = RtkSvr::new();
    svr.format = [0, 0, format];
    svr.raw[0].time = rover;
    svr.rtcm[0].time = rover;
    /* decoded ST2 for GPS PRN 3 (sat index 3) carries IODE 42 in the real
    fixture; sat 4 remains intentionally mismatched as the negative gate */
    svr.nav_eph[2].iode = 42;
    svr.buff[2] = vec![0u8; bytes.len().max(8192)];
    svr.buff[2][..bytes.len()].copy_from_slice(bytes);
    svr.nb[2] = bytes.len() as i32;
    svr
}

fn extract_sbf_l6_frames(buf: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 8 <= buf.len() {
        if buf[i] != b'$' || buf[i + 1] != b'@' {
            i += 1;
            continue;
        }
        let id = (buf[i + 4] as usize | ((buf[i + 5] as usize) << 8)) & 0x1FFF;
        let len = buf[i + 6] as usize | ((buf[i + 7] as usize) << 8);
        if len < 8 || i + len > buf.len() {
            break;
        }
        if (id == 4069 || id == 4270 || id == 4271) && len >= 272 {
            for k in 0..250usize {
                out.push(buf[i + 20 + 4 * (k / 4) + 3 - k % 4]);
            }
        }
        i += len;
    }
    out
}

fn assert_sat3_copied(svr: &RtkSvr, orbit_sec: i64) {
    let nav = &svr.nav_ssr_ch[2];
    assert_eq!(nav.iode, 42, "matching ephemeris IODE admitted");
    assert_eq!(nav.iod[0], 10);
    assert_eq!(nav.iod[1], 10);
    assert!(
        (nav.deph[0] - 0.1744).abs() < 1e-12
            && (nav.deph[1] - 0.6592).abs() < 1e-12
            && (nav.deph[2] + 0.16).abs() < 1e-12,
        "orbit correction copied into nav.ssr_ch[0]: {:?}",
        nav.deph
    );
    assert!(
        nav.dclk[0].abs() > 0.1,
        "clock correction copied into nav.ssr_ch[0]: {:?}",
        nav.dclk
    );
    assert_eq!(nav.t0[0].sec, orbit_sec);
    assert!(nav.t0[1].sec >= orbit_sec);
}

#[test]
fn golden_rtksvr_sbf_madoca_l6e_ret15_update_ssr() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture("l6route_g5.sbf");
            /* first ret15 completion byte in the real container capture */
            let bytes = &bytes[..5984];
            let rover = Gtime::gpst(2440, 259170.0);
            let mut svr = prepare_input(bytes, mrtk_rcv::STRFMT_SEPT, rover);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction-only container emits no rover epoch"
            );

            assert_eq!(
                svr.raw[2].ssr[2].update, 0,
                "upstream consumes the input-side update flag even when other satellites are rejected"
            );
            assert_sat3_copied(&svr, 1791935975);
            assert_eq!(
                svr.nav_ssr_ch[3].t0[0].sec, 0,
                "IODE-mismatched GPS PRN4 correction stays out of nav.ssr_ch[0]"
            );
            assert_eq!(svr.nmsg[2][7], 1, "one completed SSR message counted");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_dgs_madoca_l6e_ret15_update_ssr() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture("l6route_dgs_l6e.dgs");
            /* first ret15 completion byte in the rewrapped DGS capture */
            let bytes = &bytes[..1841];
            let rover = Gtime::gpst(2446, 0.0);
            let mut svr = prepare_input(bytes, mrtk_rcv::STRFMT_DGS, rover);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction-only DGS container emits no rover epoch"
            );

            assert_sat3_copied(&svr, 1795564775);
            assert_eq!(svr.nmsg[2][7], 1, "one completed DGS SSR message counted");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_ubx_madoca_l6e_ret15_update_ssr() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture("l6route_ubx_l6e.ubx");
            /* first ret15 completion byte in the UBX capture */
            let bytes = &bytes[..1632];
            let rover = Gtime::gpst(2446, 0.0);
            let mut svr = prepare_input(bytes, mrtk_rcv::STRFMT_UBX, rover);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction-only UBX container emits no rover epoch"
            );

            assert_sat3_copied(&svr, 1795564775);
            assert_eq!(svr.nmsg[2][7], 1, "one completed UBX SSR message counted");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_raw_l6e_madoca_update_ssr() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let sbf = fixture("l6route_g5.sbf");
            let bytes = extract_sbf_l6_frames(&sbf);
            assert_eq!(&bytes[..4], &[0x1A, 0xCF, 0xFC, 0x1D]);
            let rover = Gtime::gpst(2440, 259170.0);
            let mut svr = prepare_input(&bytes, mrtk_rcv::STRFMT_L6E, rover);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "raw L6 correction stream emits no rover epoch"
            );

            assert_sat3_copied(&svr, 1791935975);
            assert!(
                svr.nmsg[2][7] >= 1,
                "completed raw L6E SSR messages counted: {}",
                svr.nmsg[2][7]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_madoca_l6e_ownership_and_iod_gates() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut svr = RtkSvr::new();
            svr.format[2] = mrtk_rcv::STRFMT_SEPT;
            assert!(svr.rtksvr_ssr_applicable(2, 15));

            svr.init_clas();
            assert!(
                !svr.rtksvr_ssr_applicable(2, 15),
                "CLAS context owns nav.ssr_ch[0] over MADOCA ret15"
            );
            svr.clas = None;
            for correction in [4, 5, 7] {
                svr.prcopt.correction = correction;
                assert!(
                    !svr.rtksvr_ssr_applicable(2, 15),
                    "correction={correction} owns nav.ssr_ch[0]"
                );
            }

            svr.prcopt.correction = 0;
            svr.nav_eph[2].iode = 42;
            svr.raw[2].ssr[2].update = 1;
            svr.raw[2].ssr[2].iod[0] = 10;
            svr.raw[2].ssr[2].iod[1] = 11;
            svr.raw[2].ssr[2].iode = 42;
            svr.update_ssr(2);
            assert_eq!(
                svr.nav_ssr_ch[2].t0[0].sec, 0,
                "orbit/clock iod mismatch is not copied"
            );
            assert_eq!(
                svr.raw[2].ssr[2].update, 1,
                "iod mismatch preserves the input update flag for a later consistent set"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn zero_iode_madoca_orbit_does_not_match_empty_ephemeris_slot() {
    let mut svr = mrtk_rtksvr::svr::RtkSvr::new();
    svr.format[0] = mrtk_rcv::STRFMT_QGC;
    let t = mrtk_core::time::Gtime {
        sec: 1_796_365_295,
        frac: 0.0,
    };
    let mut correction = mrtk_rcv::mcssr::Ssr::default();
    correction.t0[0] = t;
    correction.t0[1] = t;
    correction.iod[0] = 2;
    correction.iod[1] = 2;
    correction.iode = 0;
    correction.update = 1;
    svr.qgc[0].ssr[79] = correction;

    svr.update_ssr(0);

    assert_eq!(
        svr.nav_ssr_ch[79].t0[0].sec, 0,
        "upstream empty ephemeris slots carry iode=-1, so a zero-IODE SSR orbit is not copied"
    );
}
