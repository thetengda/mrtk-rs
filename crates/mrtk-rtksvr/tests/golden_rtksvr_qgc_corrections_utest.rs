//! fidelity: rtksvr correction-service redirection for receiver-recovered QGC
//! Galileo HAS (ret18) and BeiDou PPP-B2b (ret14) messages. Decoded service
//! corrections enter nav.ssr_ch[0] only through the upstream iod/freshness gate.

use mrtk_rtksvr::svr::RtkSvr;

const EX_NAVTIME: [u8; 56] = [
    0x51, 0x47, 0x08, 0x21, 0x30, 0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x0D, 0x1F, 0x2F, 0xFB, 0x00,
    0x59, 0x09, 0x03, 0xA5, 0xCD, 0x21, 0xE9, 0x07, 0x0B, 0x16, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xBB, 0xDF,
];

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/{name}")),
    )
    .unwrap()
}

fn prepare_qgc(bytes: &[u8]) -> Box<RtkSvr> {
    let mut svr = RtkSvr::new();
    svr.format = [0, 0, mrtk_rcv::STRFMT_QGC];
    svr.buff[2] = vec![0u8; bytes.len().max(8192)];
    svr.buff[2][..bytes.len()].copy_from_slice(bytes);
    svr.nb[2] = bytes.len() as i32;
    svr
}

fn feed(svr: &mut RtkSvr, bytes: &[u8]) {
    svr.buff[2] = vec![0u8; bytes.len().max(8192)];
    svr.buff[2][..bytes.len()].copy_from_slice(bytes);
    svr.nb[2] = bytes.len() as i32;
    svr.decoderaw(2);
}

fn checksum(f: &mut [u8]) {
    let n = f.len();
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for byte in &f[2..n - 2] {
        c1 = c1.wrapping_add(*byte);
        c2 = c2.wrapping_add(c1);
    }
    f[n - 2] = c1;
    f[n - 1] = c2;
}

fn make_navtime(week: i32, tow_ms: u32, status: u8) -> [u8; 56] {
    let mut f = EX_NAVTIME;
    f[6 + 1] = status;
    f[6 + 10] = (week & 0xFF) as u8;
    f[6 + 11] = ((week >> 8) & 0xFF) as u8;
    for i in 0..4 {
        f[6 + 12 + i] = ((tow_ms >> (8 * i)) & 0xFF) as u8;
    }
    checksum(&mut f);
    f
}

fn make_qgc(grp: u8, num: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len();
    let mut f = vec![0u8; len + 8];
    f[0] = 0x51;
    f[1] = 0x47;
    f[2] = grp;
    f[3] = num;
    f[4] = (len & 0xFF) as u8;
    f[5] = ((len >> 8) & 0xFF) as u8;
    f[6..6 + len].copy_from_slice(payload);
    checksum(&mut f);
    f
}

fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u32) {
    for i in 0..len {
        let sh = len - 1 - i;
        let bit = if sh >= 32 { 0 } else { (data >> sh) & 1 };
        let idx = pos + i;
        if bit != 0 {
            buff[idx / 8] |= 1 << (7 - idx % 8);
        } else {
            buff[idx / 8] &= !(1 << (7 - idx % 8));
        }
    }
}

fn put_mt1_header(msg: &mut [u8], toh: u32, flags6: u32, mid: u32, iodset: u32) {
    setbitu(msg, 0, 12, toh);
    setbitu(msg, 12, 6, flags6);
    setbitu(msg, 18, 4, 0);
    setbitu(msg, 22, 5, mid);
    setbitu(msg, 27, 5, iodset);
}

fn wrap_has_message(msg: &[u8]) -> Vec<u8> {
    let mut pay = vec![0u8; 24 + msg.len()];
    pay[24..].copy_from_slice(msg);
    pay[0] = 1; /* MsgVer */
    pay[4] = 1; /* PRN E01 */
    pay[5] = 1; /* operational */
    pay[6] = 1; /* MT1 */
    pay[8] = (msg.len() / 53) as u8;
    make_qgc(0x0A, 0xE6, &pay)
}

fn has_orbit_clock_frames() -> (Vec<u8>, Vec<u8>) {
    /* same mask+orbit then clock vectors as golden_qgc_has_chain/golden_has_mt1(C) */
    let mut m1 = [0u8; 2 * 53];
    put_mt1_header(&mut m1, 0, 0x30, 0, 5);
    let mut bp = 32;
    setbitu(&mut m1, bp, 4, 1);
    bp += 4;
    setbitu(&mut m1, bp, 4, 2);
    bp += 4;
    setbitu(&mut m1, bp, 1, 1);
    bp += 40;
    setbitu(&mut m1, bp, 1, 1);
    bp += 16;
    setbitu(&mut m1, bp, 1, 0);
    bp += 1;
    setbitu(&mut m1, bp, 3, 0);
    bp += 3;
    bp += 6;
    setbitu(&mut m1, bp, 4, 0);
    bp += 4;
    setbitu(&mut m1, bp, 10, 42);
    bp += 10;
    setbitu(&mut m1, bp, 13, 100);
    bp += 13;
    setbitu(&mut m1, bp, 12, 50);
    bp += 12;
    setbitu(&mut m1, bp, 12, 25);

    let mut m2 = [0u8; 53];
    put_mt1_header(&mut m2, 0, 0x08, 0, 5);
    bp = 32;
    setbitu(&mut m2, bp, 4, 0);
    bp += 4;
    setbitu(&mut m2, bp, 2, 0);
    bp += 2;
    setbitu(&mut m2, bp, 13, 80);
    (wrap_has_message(&m1), wrap_has_message(&m2))
}

#[test]
fn golden_rtksvr_correction_context_allocation_contract() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let strs = [0i32; 8];
            let paths: [String; 8] = std::array::from_fn(|_| String::new());
            let formats = [0, 0, mrtk_rcv::STRFMT_QGC];
            for (correction, want_has, want_b2b) in
                [(4, true, false), (5, false, true), (0, false, false)]
            {
                let mut svr = RtkSvr::new();
                let prcopt = mrtk_opt::types::PrcOpt {
                    correction,
                    ..Default::default()
                };
                svr.start(
                    10, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
                )
                .expect("start");
                let got = svr
                    .with_worker(|w| (w.has.is_some(), w.b2b.is_some(), w.nav.getseleph(4)))
                    .expect("live worker");
                assert_eq!(
                    got,
                    (want_has, want_b2b, i32::from(correction == 5)),
                    "correction={correction}"
                );
                svr.stop();
            }

            let mut svr = RtkSvr::new();
            let mut prcopt = mrtk_opt::types::PrcOpt {
                correction: 5,
                ..Default::default()
            };
            svr.start(
                10, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
            )
            .expect("start b2b");
            svr.stop();
            assert!(svr.b2b.is_some(), "B2B context allocated before restart");
            svr.b2b.as_mut().unwrap().iodssr = 99;
            prcopt.correction = 0;
            svr.start(
                10, 4096, &strs, &paths, &formats, 0, 0, 0, &[0.0; 3], &prcopt,
            )
            .expect("restart correction-off");
            assert!(
                svr.with_worker(|w| w.b2b.is_none() && w.nav.getseleph(4) == 0)
                    .expect("live worker"),
                "restart drops stale B2B context and ephemeris selection"
            );
            svr.stop();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_qgc_b2b_real_fixture_copy() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = fixture("qgc_lg290p.bin");
            let mut svr = prepare_qgc(&bytes);
            svr.prcopt.correction = 5;
            svr.b2b = Some(mrtk_nav::b2b::B2b::default());
            assert_eq!(svr.decoderaw(2), 0, "correction-only QGC input");

            let nav = &svr.nav_ssr_ch[0];
            assert_eq!(nav.iod[0], 2);
            assert_eq!(nav.iod[1], 2);
            assert_eq!(nav.t0[0].sec, 1_795_509_413);
            assert_eq!(nav.t0[1].sec, 1_795_509_444);
            assert!(
                (nav.deph[0] + 0.1408).abs() < 1e-12
                    && (nav.deph[1] - 1.4912).abs() < 1e-12
                    && (nav.deph[2] + 0.3904).abs() < 1e-12,
                "B2B GPS PRN1 orbit copied: {:?}",
                nav.deph
            );
            assert!(
                (nav.dclk[0] + 0.3232).abs() < 1e-12,
                "B2B GPS PRN1 clock copied: {:?}",
                nav.dclk
            );
            assert_eq!(nav.vendor, mrtk_nav::b2b::SSR_VENDOR_B2B);
            assert_eq!(
                svr.b2b.as_ref().unwrap().ssr[0].update,
                0,
                "copy consumes input-side update flag"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_qgc_has_orbit_clock_gate_copy() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut svr = prepare_qgc(&[]);
            svr.prcopt.correction = 4;
            svr.has = Some(mrtk_nav::has::Has::default());
            let (orbit_frame, clock_frame) = has_orbit_clock_frames();
            let mut first = Vec::new();
            first.extend_from_slice(&make_navtime(2300, 3_601_000, 2));
            first.extend_from_slice(&orbit_frame);
            feed(&mut svr, &first);

            let gal1 = mrtk_nav::has::satno_of(mrtk_nav::has::SYS_GAL, 1);
            let idx = (gal1 - 1) as usize;
            assert_eq!(
                svr.nav_ssr_ch[idx].t0[0].sec, 0,
                "orbit-only correction is not copied before matching clock iod"
            );
            assert_eq!(
                svr.has.as_ref().unwrap().ssr[idx].update,
                1,
                "iod mismatch leaves the input update pending"
            );

            feed(&mut svr, &clock_frame);
            let nav = &svr.nav_ssr_ch[idx];
            assert_eq!(nav.iode, 42);
            assert_eq!(nav.iod[0], 5);
            assert_eq!(nav.iod[1], 5);
            assert!(nav.t0[0].sec != 0 && nav.t0[1].sec != 0);
            assert!(
                (nav.deph[0] + 0.25).abs() < 1e-12
                    && (nav.deph[1] + 0.4).abs() < 1e-12
                    && (nav.deph[2] + 0.2).abs() < 1e-12,
                "HAS orbit copied: {:?}",
                nav.deph
            );
            assert!(
                (nav.dclk[0] - 0.2).abs() < 1e-12,
                "HAS clock copied: {:?}",
                nav.dclk
            );
            assert_eq!(
                svr.has.as_ref().unwrap().ssr[idx].update,
                0,
                "copy consumes input-side update flag"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
