//! fidelity: utest_qgc.c — QGC stream lanes: container validation, spec
//! examples, NAV-TIME rate gating, HAS chain, false syncs, embedded-RTCM3
//! copyback, and shared input dispatch. Deferral (ledger-noted): ret5 station
//! copyback still lacks a full upstream sta_t object in shared Raw.

use mrtk_rcv::mcssr::{satno, SYS_GAL, SYS_QZS};
use mrtk_rcv::qgc::*;
use mrtk_rcv::sbf::Raw;

const EX_NAVTIME: [u8; 56] = [
    0x51, 0x47, 0x08, 0x21, 0x30, 0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x0D, 0x1F, 0x2F, 0xFB, 0x00,
    0x59, 0x09, 0x03, 0xA5, 0xCD, 0x21, 0xE9, 0x07, 0x0B, 0x16, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xBB, 0xDF,
];

const EX_PPPB2B: [u8; 93] = [
    0x51, 0x47, 0x0A, 0xB2, 0x55, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x3C, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x35,
    0xFC, 0x49, 0x04, 0x40, 0x01, 0x3F, 0x77, 0x04, 0x00, 0x11, 0x00, 0x04, 0x40, 0x01, 0x10, 0x00,
    0x44, 0x00, 0x11, 0x00, 0x05, 0x80, 0x00, 0x5F, 0x6B, 0x84, 0x00, 0x11, 0x00, 0x07, 0x7D, 0x63,
    0x10, 0x00, 0x78, 0x17, 0x0F, 0xFD, 0xD1, 0x02, 0x57, 0x10, 0x00, 0x44, 0x00, 0x11, 0x00, 0x04,
    0x40, 0x01, 0x10, 0x00, 0x58, 0x7F, 0x00, 0x01, 0x81, 0x36, 0xB0, 0x2B, 0xC6,
];

const EX_QZSSL6: [u8; 282] = [
    0x51, 0x47, 0x0A, 0xB6, 0x12, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0xC3, 0x81, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1A, 0xCF,
    0xFC, 0x1D, 0xC3, 0xA9, 0x7F, 0x48, 0xAB, 0x08, 0x92, 0x88, 0xC0, 0x3A, 0xA8, 0x40, 0x30, 0x02,
    0x02, 0x93, 0xDF, 0xDF, 0xF5, 0xD5, 0xDE, 0x43, 0x1C, 0x00, 0x00, 0x02, 0x04, 0x80, 0x04, 0x70,
    0x00, 0x00, 0x00, 0x00, 0x82, 0x40, 0x7F, 0x49, 0xE8, 0x11, 0x08, 0x04, 0x7F, 0xED, 0x40, 0x0E,
    0x9F, 0xE2, 0x01, 0x8B, 0x02, 0xB1, 0x02, 0x5C, 0x00, 0x5C, 0x06, 0x2F, 0xB1, 0x9F, 0xEA, 0xBF,
    0xEA, 0xBF, 0xF6, 0x00, 0x5D, 0x07, 0x7B, 0xF1, 0x03, 0xE8, 0xA7, 0xF5, 0x10, 0x6E, 0xDF, 0xD2,
    0x5A, 0x04, 0xA2, 0x3B, 0xFD, 0x0D, 0xFC, 0x40, 0x30, 0x0E, 0xFC, 0x5C, 0x02, 0x20, 0x0B, 0xC8,
    0xBF, 0x0B, 0x03, 0x98, 0x0D, 0x60, 0x5F, 0x0A, 0x80, 0xD4, 0x03, 0x98, 0xBF, 0x68, 0xFF, 0xDF,
    0x03, 0x82, 0x87, 0xD5, 0x4F, 0xBA, 0x01, 0x8C, 0xD7, 0xF0, 0x88, 0x4B, 0xFE, 0xD4, 0x31, 0xF4,
    0x34, 0x08, 0xA0, 0x3A, 0x19, 0xFC, 0xE7, 0xF0, 0x10, 0x01, 0x17, 0x7C, 0x3A, 0xFD, 0xB8, 0x23,
    0x04, 0xBF, 0xB5, 0x1F, 0xF2, 0xFF, 0xE8, 0x93, 0xF7, 0x4C, 0x01, 0xC0, 0x04, 0x13, 0xBE, 0xD9,
    0x00, 0x2B, 0xFE, 0xA2, 0x77, 0xDE, 0xD0, 0x08, 0x7F, 0xD8, 0x4E, 0xFA, 0xBD, 0xFF, 0x70, 0x03,
    0x09, 0xDF, 0x89, 0xBF, 0xFA, 0x00, 0xCA, 0x5F, 0xCD, 0x1F, 0xB5, 0xFD, 0xCD, 0x2F, 0xD1, 0xB0,
    0x0D, 0xFF, 0x8E, 0x97, 0xBF, 0x17, 0xF6, 0x80, 0x55, 0xFD, 0x29, 0xA0, 0x4A, 0x20, 0x01, 0xFE,
    0x80, 0x28, 0x00, 0x05, 0xC0, 0xA7, 0xF3, 0x00, 0x15, 0x9C, 0xCD, 0xE1, 0x8B, 0xC4, 0xEE, 0x2D,
    0xE8, 0x5C, 0xD1, 0xF1, 0x28, 0xF9, 0xA2, 0x81, 0x83, 0xDF, 0xEB, 0x8E, 0x1B, 0x5F, 0xFE, 0x18,
    0xF7, 0xD9, 0x21, 0x54, 0x33, 0x1C, 0x5C, 0x10, 0x02, 0x5B,
];

const EX_HASE6: [u8; 138] = [
    0x51, 0x47, 0x0A, 0xE6, 0x82, 0x00, 0x01, 0x00, 0x00, 0x00, 0x22, 0x01, 0x01, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x38, 0xB2,
    0x00, 0xE8, 0x50, 0xE9, 0xA0, 0x5E, 0x7F, 0xC6, 0x0D, 0x00, 0x31, 0xFF, 0x2E, 0x00, 0x00, 0x5B,
    0xFE, 0x50, 0x2C, 0xC0, 0xE1, 0x00, 0x00, 0x2F, 0x77, 0xE0, 0x0B, 0x20, 0xC6, 0xE5, 0x3F, 0x49,
    0x79, 0xF0, 0x10, 0x50, 0x11, 0xF8, 0xCB, 0xEB, 0x7F, 0x31, 0x04, 0x67, 0xD0, 0x80, 0xF2, 0x05,
    0xC0, 0x0E, 0x81, 0xB2, 0x00, 0xE8, 0x50, 0xE9, 0xA0, 0x5E, 0x7F, 0xC6, 0x0D, 0x00, 0x31, 0xFF,
    0x2E, 0x00, 0x00, 0x5B, 0xFE, 0x50, 0x2C, 0xC0, 0xE1, 0x00, 0x00, 0x2F, 0x77, 0xE0, 0x0B, 0x20,
    0xC6, 0xE5, 0x3F, 0x49, 0x79, 0xF0, 0x10, 0x50, 0x11, 0xF8, 0xCB, 0xEB, 0x7F, 0x31, 0x04, 0x67,
    0xD0, 0x80, 0xF2, 0x05, 0xC0, 0x0E, 0x81, 0xC8, 0xC1, 0xAD,
];

const GQGSV: &[u8] = b"$GQGSV,1,1,00,1*65\r\n";

fn feed(inp: &mut Raw, buff: &[u8]) -> i32 {
    let mut ret = 0;
    for &b in buff {
        let r = input_qgc_raw(inp, b);
        if r != 0 {
            ret = r;
        }
    }
    ret
}

fn make_navtime(f: &mut [u8], week: i32, tow_ms: u32, status: u8) {
    f.copy_from_slice(&EX_NAVTIME);
    f[6 + 1] = status;
    f[6 + 10] = (week & 0xFF) as u8;
    f[6 + 11] = ((week >> 8) & 0xFF) as u8;
    for i in 0..4 {
        f[6 + 12 + i] = ((tow_ms >> (8 * i)) & 0xFF) as u8;
    }
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for i in 2..EX_NAVTIME.len() - 2 {
        c1 = c1.wrapping_add(f[i]);
        c2 = c2.wrapping_add(c1);
    }
    let n = EX_NAVTIME.len();
    f[n - 2] = c1;
    f[n - 1] = c2;
}

fn make_qgc(f: &mut [u8], grp: u8, num: u8, payload: &[u8]) -> usize {
    let len = payload.len();
    f[0] = 0x51;
    f[1] = 0x47;
    f[2] = grp;
    f[3] = num;
    f[4] = (len & 0xFF) as u8;
    f[5] = ((len >> 8) & 0xFF) as u8;
    f[6..6 + len].copy_from_slice(payload);
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for i in 2..6 + len {
        c1 = c1.wrapping_add(f[i]);
        c2 = c2.wrapping_add(c1);
    }
    f[6 + len] = c1;
    f[7 + len] = c2;
    len + 8
}

fn fix_checksum(f: &mut [u8]) {
    let n = f.len();
    let mut c1 = 0u8;
    let mut c2 = 0u8;
    for i in 2..n - 2 {
        c1 = c1.wrapping_add(f[i]);
        c2 = c2.wrapping_add(c1);
    }
    f[n - 2] = c1;
    f[n - 1] = c2;
}

#[test]
fn golden_qgc_container() {
    let ex: [&[u8]; 4] = [&EX_NAVTIME, &EX_PPPB2B, &EX_QZSSL6, &EX_HASE6];
    for e in ex {
        assert_eq!(qgc_frame_len(e, 3), 0, "partial header needs more bytes");
        assert_eq!(
            qgc_frame_len(e, 6) as usize,
            e.len(),
            "frame length from header"
        );
        assert!(qgc_frame_ok(e, e.len()), "spec example checksum");
    }
    let mut bad = EX_PPPB2B;
    bad[40] ^= 0x01;
    assert!(
        !qgc_frame_ok(&bad, bad.len()),
        "corrupted checksum rejected"
    );
    /* "QG" of $GQGSV: group 'S' is not a QGC group */
    let mut n = 0;
    for k in 1..=4usize {
        n = k;
        if qgc_frame_len(&GQGSV[2..], k) < 0 {
            break;
        }
    }
    assert_eq!(n, 3, "$GQGSV rejected at the group byte");
    let mut bad2 = [0u8; 6];
    bad2.copy_from_slice(&EX_PPPB2B[..6]);
    bad2[4] = 0x56;
    assert!(
        qgc_frame_len(&bad2, 6) < 0,
        "PPP-B2b with a wrong length rejected"
    );
}

#[test]
fn golden_qgc_examples() {
    let mut inp = Raw::default();
    let mut f = [0u8; 282];
    assert_eq!(
        feed(&mut inp, &EX_PPPB2B),
        0,
        "PPP-B2b not staged before NAV-TIME"
    );
    assert_eq!(
        feed(&mut inp, &EX_HASE6),
        0,
        "HAS not staged before NAV-TIME"
    );
    f[..EX_NAVTIME.len()].copy_from_slice(&EX_NAVTIME);
    make_navtime(&mut f[..EX_NAVTIME.len()], 2393, 567124251, 2);
    feed(&mut inp, &f[..EX_NAVTIME.len()]);
    assert_eq!(feed(&mut inp, &EX_NAVTIME), 0, "NAV-TIME returns 0");
    let (tow, week) = mrtk_rcv::l6time::time2gpst(inp.time);
    assert!(
        week == 2393 && (tow - 567125.251).abs() < 1e-9,
        "NAV-TIME week / tow: {week} {tow}"
    );
    assert!(
        inp.qgc.time.timediff(&inp.time) == 0.0,
        "NAV-TIME also sets rtcm time"
    );
    assert_eq!(feed(&mut inp, &EX_PPPB2B), 14, "PPP-B2b staged");
    assert_eq!(inp.b2b_prn, 60, "PPP-B2b PRN");
    assert!(
        inp.b2b_msg[..60] == EX_PPPB2B[6 + 24..6 + 24 + 60] && (inp.b2b_msg[60] & 0x03) == 0,
        "PPP-B2b 486 bits"
    );
    assert!(
        inp.b2b_time.timediff(&inp.time) == 0.0,
        "PPP-B2b time from NAV-TIME"
    );
    assert_eq!(feed(&mut inp, &EX_HASE6), 18, "HAS message staged");
    let msg = qgc_has_msg(&inp).expect("staged");
    assert!(
        msg.len() == 106 && msg == &EX_HASE6[6 + 24..6 + 24 + 106],
        "HAS message = 2 pages of 53 bytes"
    );
    assert_eq!(inp.has_prn, 34, "HAS PRN");
    /* TOH 907 against a NAV-TIME 1925 s past the hour: the latency gate refuses */
    let mut has = mrtk_nav::has::Has::default();
    let r = mrtk_nav::has::has_input_msg(&mut has, inp.has_prn, msg, inp.has_time);
    assert!(r < 0, "spec HAS example refused (latency): {r}");
    assert_eq!(
        mrtk_nav::has::has_input_msg(&mut has, inp.has_prn, &[], inp.has_time),
        0,
        "empty HAS message ignored"
    );
    assert_eq!(feed(&mut inp, &EX_QZSSL6), 10, "L6 example routes as CLAS");
    assert_eq!(inp.ephsat, satno(SYS_QZS, 195), "L6 transmitting satellite");
    assert!(
        inp.l6tag == 2393.0 * 604800.0 + 567125.251,
        "L6 tag from NAV-TIME: {}",
        inp.l6tag
    );
    /* RS status 00 -> -1 */
    let mut fx = EX_QZSSL6;
    fx[6 + 6] &= 0xFC;
    fix_checksum(&mut fx);
    assert_eq!(feed(&mut inp, &fx), -1, "RS-failed L6 frame returns -1");
    /* a NAV-TIME without synchronized time does not move the clock */
    make_navtime(&mut f[..EX_NAVTIME.len()], 2400, 1000, 1);
    let t = inp.time;
    feed(&mut inp, &f[..EX_NAVTIME.len()]);
    assert!(inp.time.timediff(&t) == 0.0, "RTC-only NAV-TIME ignored");
    assert_eq!(
        feed(&mut inp, &EX_PPPB2B),
        0,
        "PPP-B2b not staged after an RTC-only NAV-TIME"
    );
}

#[test]
fn golden_qgc_navtime_rate() {
    let mut inp = Raw::default();
    let mut nav = EX_NAVTIME;
    let tag0 = 2393.0 * 604800.0 + 567125.251;
    feed(&mut inp, &EX_NAVTIME);
    feed(&mut inp, &EX_QZSSL6);
    assert!(inp.l6tag == 0.0, "no L6 tag after a single NAV-TIME");
    make_navtime(&mut nav, 2393, 567130251, 2); /* 5 s later */
    feed(&mut inp, &nav);
    feed(&mut inp, &EX_QZSSL6);
    assert!(inp.l6tag == 0.0, "no L6 tag at a 5 s NAV-TIME interval");
    make_navtime(&mut nav, 2393, 567131251, 2); /* 1 s later */
    feed(&mut inp, &nav);
    feed(&mut inp, &EX_QZSSL6);
    assert!(
        inp.l6tag == tag0 + 6.0,
        "L6 tag at a 1 s NAV-TIME interval: {}",
        inp.l6tag
    );
    for prn in 4u8..=7 {
        /* ex_qzssl6 is PRN 195, bit 3 — frames of all satellites tagged once */
        let mut l6 = EX_QZSSL6;
        l6[6 + 5] = prn;
        fix_checksum(&mut l6);
        feed(&mut inp, &l6);
        assert!(
            inp.l6tag == tag0 + 6.0,
            "frames of all satellites in the same second tagged (prn {prn})"
        );
    }
    feed(&mut inp, &EX_QZSSL6);
    assert!(
        inp.l6tag == 0.0,
        "no L6 tag once NAV-TIME stops (2nd frame of a satellite)"
    );
}

fn setbitu(buff: &mut [u8], pos: usize, len: usize, val: u32) {
    for i in 0..len {
        let bit = (val >> (len - 1 - i)) & 1;
        let idx = (pos + i) / 8;
        let shift = 7 - (pos + i) % 8;
        buff[idx] = (buff[idx] & !(1 << shift)) | ((bit as u8) << shift);
    }
}

#[test]
fn golden_qgc_has_chain() {
    /* MT1 of TOH 900, mask + orbit, MID 0, IOD set 5, one Galileo satellite */
    let mut pay = [0u8; 24 + 2 * 53];
    let m_off = 24;
    let mut m = vec![0u8; 2 * 53];
    setbitu(&mut m, 0, 12, 900);
    setbitu(&mut m, 12, 6, 0x30);
    setbitu(&mut m, 27, 5, 5);
    let mut bp = 32;
    setbitu(&mut m, bp, 4, 1); /* Nsys */
    bp += 4;
    setbitu(&mut m, bp, 4, 2); /* GNSS ID: Galileo */
    bp += 4;
    setbitu(&mut m, bp, 1, 1); /* satellite mask: PRN 1 */
    bp += 40;
    setbitu(&mut m, bp, 1, 1); /* signal mask: signal 0 */
    bp += 16 + 1 + 3 + 6 + 4;
    setbitu(&mut m, bp, 10, 42); /* IODref */
    bp += 10;
    setbitu(&mut m, bp, 13, 100); /* radial */
    pay[m_off..m_off + m.len()].copy_from_slice(&m);
    pay[0] = 1; /* MsgVer */
    pay[4] = 1; /* PRN E01 */
    pay[5] = 1; /* operational */
    pay[6] = 1; /* MT1 */
    pay[8] = 2; /* pages */
    let mut f = [0u8; 8 + 24 + 2 * 53];
    let n = make_qgc(&mut f, 0x0A, 0xE6, &pay);
    let mut inp = Raw::default();
    let mut nav = EX_NAVTIME;
    make_navtime(&mut nav, 2400, (3600 * 10 + 903) * 1000, 2); /* 3 s after the TOH */
    feed(&mut inp, &nav);
    assert_eq!(feed(&mut inp, &f[..n]), 18, "chain: HAS frame staged");
    let msg = qgc_has_msg(&inp).expect("staged").to_vec();
    assert!(msg.len() == 106, "chain: staged message");
    let mut has = mrtk_nav::has::Has::default();
    let r = mrtk_nav::has::has_input_msg(&mut has, inp.has_prn, &msg, inp.has_time);
    assert!(r == 10, "chain: MT1 decoded: {r}");
    let sat = satno(SYS_GAL, 1);
    assert!(
        sat > 0
            && has.ssr[(sat - 1) as usize].t0[0].sec != 0
            && has.ssr[(sat - 1) as usize].iode == 42,
        "chain: orbit applied"
    );
}

#[test]
fn golden_qgc_false_sync() {
    let mut inp = Raw::default();
    let mut buff = Vec::new();
    buff.extend_from_slice(GQGSV);
    buff.extend_from_slice(&EX_NAVTIME);
    feed(&mut inp, &buff);
    let (tow, week) = mrtk_rcv::l6time::time2gpst(inp.time);
    assert!(
        week == 2393 && (tow - 567125.251).abs() < 1e-9,
        "NAV-TIME after $GQGSV decoded"
    );
    let mut bad = EX_PPPB2B;
    bad[50] ^= 0x80;
    assert_eq!(feed(&mut inp, &bad), -1, "bad checksum returns -1");
    assert_eq!(
        feed(&mut inp, &EX_PPPB2B),
        14,
        "frame after a bad one decoded"
    );
    let mut buff2 = vec![0xD3u8, 0xFF]; /* not an RTCM3 header */
    buff2.extend_from_slice(&EX_PPPB2B);
    assert_eq!(
        feed(&mut inp, &buff2),
        14,
        "frame after a stray 0xD3 decoded"
    );
    let mut buff3 = vec![b'Q'];
    buff3.extend_from_slice(&EX_PPPB2B);
    assert_eq!(feed(&mut inp, &buff3), 14, "frame after a lone 'Q' decoded");
}

/* ---- rtcm3/real lanes — with the ephemeris decode chain ported these are
no longer deferred ---- */

#[test]
fn golden_qgc_rtcm3() {
    let data = data_file("GMSD7_20121014.rtcm3");
    let mut inp = Raw::default();
    let mut nav = EX_NAVTIME;
    make_navtime(&mut nav, 1710, 3600000, 2); /* 2012-10-14 in GPS week 1710 */
    feed(&mut inp, &nav);
    let mut nobs = 0;
    let mut neph = 0;
    let mut nsta = 0;
    let mut week = 0;
    let mut ephok = true;
    let mut tow_ms = 3600000u32;
    let mut i = 0usize;
    while i + 3 <= data.len() {
        let len = (((data[i + 1] & 3) as usize) << 8 | data[i + 2] as usize) + 6;
        if data[i] != 0xD3 || i + len > data.len() {
            break;
        }
        let r = feed(&mut inp, &data[i..i + len]);
        if r == 1 {
            nobs += 1;
            assert!(inp.rtcm.obs.n > 0, "observations present");
            let (w, _) = inp.rtcm.obs.data[0].time.time2gpst();
            week = w;
            /* frames tagged by NAV-TIME, not by the observation epoch */
            feed(&mut inp, &EX_QZSSL6);
            assert!(
                inp.l6tag == 1710.0 * 604800.0 + tow_ms as f64 * 1e-3,
                "L6 tag from NAV-TIME after an RTCM3 epoch: {}",
                inp.l6tag
            );
        } else if r == 2 {
            neph += 1;
            let sat = inp.ephsat;
            if (33..=59).contains(&sat) {
                ephok &=
                    inp.rtcm.nav_geph[0].sat != 0 || inp.rtcm.nav_geph.iter().any(|g| g.sat == sat);
            } else {
                ephok &= inp.rtcm.nav_eph[(sat - 1) as usize].sat == sat;
            }
        } else if r == 5 {
            nsta += 1;
        }
        /* QGC and NMEA between the RTCM3 frames */
        feed(&mut inp, GQGSV);
        tow_ms += 1000;
        make_navtime(&mut nav, 1710, tow_ms, 2);
        feed(&mut inp, &nav);
        i += len;
    }
    assert!(nobs >= 1, "RTCM3 observation epoch");
    assert_eq!(week, 1710, "MSM week from NAV-TIME");
    assert!(
        neph >= 2 && ephok,
        "RTCM3 ephemerides at the rtcm index: neph={neph} ephok={ephok}"
    );
    assert!(nsta >= 1, "RTCM3 1033 station data");
}

fn data_file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn golden_qgc_real() {
    let buf = data_file("qgc_lg290p.bin");
    let mut inp = Raw::default();
    let (mut n14, mut n15, mut nerr, mut n17, mut nl6) = (0, 0, 0, 0, 0);
    let (mut tagok, mut other, mut timeok) = (true, true, true);
    let mut last = 0.0f64;
    for &c in &buf {
        let r = input_qgc_raw(&mut inp, c);
        if r == 14 {
            n14 += 1;
        } else if r == 15 {
            /* raw->time is the latest NAV-TIME here (no RTCM3 in the file) */
            n15 += 1;
            timeok &= inp.rtcm.time.timediff(&inp.time) == 0.0;
        } else if r == -1 {
            /* the other -1s are the MADOCA decoder's PRN lock rejecting frames
            of a satellite it is not locked to */
            if inp.len == 6 + 274 + 2 && (inp.buff[6 + 6] & 3) != 1 && (inp.buff[6 + 6] & 3) != 2 {
                nerr += 1;
            } else {
                other &= inp.len == 6 + 274 + 2 && (inp.buff[6 + 6] & 0x80) == 0;
            }
        } else if r == 17 {
            n17 += 1;
        }
        if inp.nbyte == 0 && inp.len == 6 + 274 + 2 && r != -1 && inp.l6tag != last {
            nl6 += 1;
            tagok &= inp.l6tag > last && inp.l6tag == inp.l6tag.floor();
            last = inp.l6tag;
        }
    }
    assert_eq!(n14, 48, "48 PPP-B2b messages");
    assert_eq!(nerr, 30, "30 RS-failed L6 frames");
    assert!(other, "other -1 only from L6E frames");
    assert_eq!(n17, 6, "6 QZNMA frames");
    assert!(
        n15 > 0 && timeok,
        "MADOCA decode keeps rtcm time at NAV-TIME"
    );
    assert!(
        nl6 > 0 && tagok,
        "L6 tags increase on whole NAV-TIME seconds"
    );
    println!("real: n14={n14} n15={n15} nerr={nerr} n17={n17} nl6={nl6}");
}

#[test]
fn shared_input_raw_dispatches_qgc_navtime_and_pppb2b() {
    /* upstream input_raw STRFMT_QGC dispatches to input_qgc rather than
    requiring a protocol-specific input owner. */
    let mut raw = mrtk_rcv::sbf::Raw::default();
    let mut rets = Vec::new();
    for b in EX_NAVTIME.iter().chain(EX_PPPB2B.iter()) {
        let ret = mrtk_rcv::input_raw(&mut raw, mrtk_rcv::STRFMT_QGC, *b);
        if ret != 0 {
            rets.push(ret);
        }
    }
    assert_eq!(rets, [14]);
    assert_eq!(raw.b2b_prn, 60);
    assert!(raw.b2b_time.sec != 0);
}

#[test]
fn input_rawf_qgc_byte_pump_honors_4096_byte_batch() {
    /* upstream input_qgcf is a byte pump over input_qgc but returns 0 after
    each batch of at most 4096 file bytes when no event was decoded. */
    let mut bytes = vec![0u8; 4096];
    bytes.extend_from_slice(&EX_NAVTIME);
    bytes.extend_from_slice(&EX_PPPB2B);
    let mut cur = std::io::Cursor::new(bytes);
    let mut raw = mrtk_rcv::sbf::Raw::default();
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_QGC, &mut cur),
        0
    );
    assert_eq!(
        mrtk_rcv::input_rawf(&mut raw, mrtk_rcv::STRFMT_QGC, &mut cur),
        14
    );
    assert_eq!(raw.b2b_prn, 60);
}

#[test]
fn shared_qgc_embedded_rtcm_station_copyback_matches_upstream() {
    /* upstream rtcm_to_raw copies rtcm->sta into raw->sta for ret5. Feed the
    upstream-oracle type1006 frame as an embedded RTCM3 stream inside QGC. */
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rtcm_sta_oracle.txt"),
    )
    .unwrap();
    let line = text.lines().find(|line| line.starts_with("1006|")).unwrap();
    let hex = line.split('|').nth(1).unwrap();
    let frame: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut raw = mrtk_rcv::sbf::Raw::default();
    let mut rets = Vec::new();
    for b in frame {
        let ret = mrtk_rcv::input_raw(&mut raw, mrtk_rcv::STRFMT_QGC, b);
        if ret != 0 {
            rets.push(ret);
        }
    }
    assert_eq!(rets, [5]);
    assert_eq!(raw.sta_name, "0123");
    assert_eq!(raw.sta_deltype, 1);
    assert_eq!(raw.sta_itrf, 20);
    assert!((raw.sta_pos[0] + 3957021.1234).abs() < 5e-5);
    assert!((raw.sta_pos[1] - 3310222.9876).abs() < 5e-5);
    assert!((raw.sta_pos[2] - 4882422.5432).abs() < 5e-5);
    assert!((raw.sta_hgt - 1.2345).abs() < 5e-5);
}

#[test]
fn shared_qgc_embedded_rtcm_type1230_copyback_matches_upstream() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/rtcm1230_glocp_oracle.txt"),
    )
    .unwrap();
    let line = text.lines().next().unwrap();
    let hex = line.split('|').nth(1).unwrap();
    let frame: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut raw = mrtk_rcv::sbf::Raw::default();
    let mut rets = Vec::new();
    for b in frame {
        let ret = mrtk_rcv::input_raw(&mut raw, mrtk_rcv::STRFMT_QGC, b);
        if ret != 0 {
            rets.push(ret);
        }
    }
    assert_eq!(rets, [5]);
    assert_eq!(raw.sta_glo_cp_align, 1);
    assert!((raw.sta_glo_cp_bias[0] - 0.12).abs() < 1e-12);
    assert!((raw.sta_glo_cp_bias[1] + 0.34).abs() < 1e-12);
    assert!((raw.sta_glo_cp_bias[2] - 1.0).abs() < 1e-12);
    assert!((raw.sta_glo_cp_bias[3] + 2.0).abs() < 1e-12);
}
