//! fidelity: utest_b2b.c sections 1-11/13-15 — PPP-B2b decoder semantics.
//! Deferral (ledger-noted): section 12 (BDS-CNAV1 ephemeris — SBF BDSCNav1
//! decoder lane) and section 16 (seleph multi-ephemeris selection lane)

use mrtk_core::time::Gtime;
use mrtk_nav::b2b::*;
use mrtk_nav::bds::{is_bdsgeo, set_bdsgeo};

/* fidelity: the upstream test is a single serial process — the GEO list is
process-global, so the lanes serialize on this lock */
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
macro_rules! serial {
    () => {
        let _serial_guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    };
}

const B2B_MSG_BYTES: usize = 61;
const GEO_PRN: i32 = 1;
const SYS_GPS: i32 = 1;
const SYS_GLO: i32 = 4;
const SYS_GAL: i32 = 8;
const SYS_CMP: i32 = 32;

fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u32) {
    for i in 0..len {
        let bit = (data >> (len - 1 - i)) & 1;
        let idx = (pos + i) / 8;
        let shift = 7 - (pos + i) % 8;
        buff[idx] = (buff[idx] & !(1 << shift)) | ((bit as u8) << shift);
    }
}
fn setbits(buff: &mut [u8], pos: usize, len: usize, data: i32) {
    setbitu(buff, pos, len, (data as u32) & ((1u32 << len) - 1));
}

fn begin_msg(msg: &mut [u8], mt: u32) -> usize {
    for b in msg.iter_mut() {
        *b = 0;
    }
    setbitu(msg, 0, 6, mt);
    6
}
fn put_head(msg: &mut [u8], mut i: usize, tod: i32, iodssr: u32) -> usize {
    setbitu(msg, i, 17, tod as u32);
    i += 17;
    i += 4;
    setbitu(msg, i, 2, iodssr);
    i += 2;
    i
}
fn finish_msg(msg: &mut [u8]) {
    let crc = b2b_crc24q(msg, B2B_CRC_BITS);
    setbitu(msg, B2B_CRC_BITS, 24, crc);
}
#[allow(clippy::too_many_arguments)]
fn put_orb(
    msg: &mut [u8],
    mut i: usize,
    slot: u32,
    iodn: u32,
    iodcorr: u32,
    dr: i32,
    da: i32,
    dc: i32,
    ucls: u32,
    uval: u32,
) -> usize {
    setbitu(msg, i, 9, slot);
    i += 9;
    setbitu(msg, i, 10, iodn);
    i += 10;
    setbitu(msg, i, 3, iodcorr);
    i += 3;
    setbits(msg, i, 15, dr);
    i += 15;
    setbits(msg, i, 13, da);
    i += 13;
    setbits(msg, i, 13, dc);
    i += 13;
    setbitu(msg, i, 3, ucls);
    i += 3;
    setbitu(msg, i, 3, uval);
    i += 3;
    i
}

fn make_mask_c09(m: &mut [u8], tod: i32, iodssr: u32, iodp: u32) {
    let mut i = begin_msg(m, B2B_MT_MASK);
    i = put_head(m, i, tod, iodssr);
    setbitu(m, i, 4, iodp);
    i += 4;
    setbitu(m, i + 8, 1, 1); /* slot 9 (BDS C09) */
    finish_msg(m);
}
fn make_orbit_c09(m: &mut [u8], tod: i32, iodssr: u32) {
    let mut i = begin_msg(m, B2B_MT_ORBIT);
    i = put_head(m, i, tod, iodssr);
    put_orb(m, i, 9, 0x055, 3, 1600, 0, 0, 0, 0);
    finish_msg(m);
}
fn make_clock_c09(m: &mut [u8], tod: i32, iodssr: u32, iodp: u32) {
    let mut i = begin_msg(m, B2B_MT_CLOCK);
    i = put_head(m, i, tod, iodssr);
    setbitu(m, i, 4, iodp);
    i += 4;
    setbitu(m, i, 5, 0); /* subtype 0 */
    i += 5;
    for k in 0..23 {
        setbitu(m, i, 3, 3);
        i += 3;
        setbits(m, i, 15, if k == 0 { -1500 } else { 0 });
        i += 15;
    }
    finish_msg(m);
}
fn make_cbias_c09(m: &mut [u8], tod: i32, iodssr: u32, dcb: i32) {
    let mut i = begin_msg(m, B2B_MT_CBIAS);
    i = put_head(m, i, tod, iodssr);
    setbitu(m, i, 5, 1);
    i += 5;
    setbitu(m, i, 9, 9);
    i += 9;
    setbitu(m, i, 4, 1);
    i += 4;
    setbitu(m, i, 4, 0); /* mode 0 -> CODE_L2I (B1I) */
    i += 4;
    setbits(m, i, 12, dcb);
    finish_msg(m);
}

fn epoch2time(y: f64, mo: f64, d: f64, h: f64, mi: f64, s: f64) -> Gtime {
    Gtime::from_epoch(&[y, mo, d, h, mi, s]).unwrap()
}

fn reception() -> (Gtime, i32) {
    /* reception time 2025/08/21 07:00:00 GPST; tod = BDT sod - 5 (5 s latency) */
    let time = epoch2time(2025.0, 8.0, 21.0, 7.0, 0.0, 0.0);
    let bdt = time.gpst2bdt();
    let (_, tow) = bdt.time2bdt();
    let sod = (tow - (tow / 86400.0).floor() * 86400.0) as i32;
    (time, sod - 5)
}

#[test]
fn golden_b2b_happy_path() {
    serial!();
    let (time, tod) = reception();
    let bds5 = satno(SYS_CMP, 5);
    let bds9 = satno(SYS_CMP, 9);
    let gps3 = satno(SYS_GPS, 3);
    assert!(bds5 > 0 && bds9 > 0 && gps3 > 0, "satno BDS5/BDS9/GPS3");
    let mut b2b = B2b::default();
    let mut m = [0u8; B2B_MSG_BYTES];
    /* MT1: mask BDS C05, C09 (slots 5,9) and GPS G03 (slot 66) */
    let mut i = begin_msg(&mut m, B2B_MT_MASK);
    i = put_head(&mut m, i, tod, 1);
    setbitu(&mut m, i, 4, 2);
    i += 4;
    setbitu(&mut m, i + 4, 1, 1); /* slot 5 */
    setbitu(&mut m, i + 8, 1, 1); /* slot 9 */
    setbitu(&mut m, i + 65, 1, 1); /* slot 66 */
    finish_msg(&mut m);
    let ret = b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    assert_eq!(ret, 0, "1: MT1 returns 0 (mask only)");
    /* MT2: 2 valid BDS orbit blocks + 4 slot-0 fillers */
    let mut i = begin_msg(&mut m, B2B_MT_ORBIT);
    i = put_head(&mut m, i, tod, 1);
    i = put_orb(&mut m, i, 5, 0x123, 3, 1000, -500, 200, 2, 5);
    i = put_orb(&mut m, i, 9, 0x0AB, 3, -300, 400, -100, 1, 2);
    for _ in 0..4 {
        i = put_orb(&mut m, i, 0, 0, 0, 0, 0, 0, 0, 0);
    }
    let _ = i;
    finish_msg(&mut m);
    let ret = b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    assert_eq!(ret, 10, "1: MT2 returns 10 (orbit updated)");
    {
        let s5 = &b2b.ssr[(bds5 - 1) as usize];
        assert!(
            (s5.deph[0] - 1000.0 * 0.0016).abs() < 1e-9,
            "1: C05 deph[0]=+dr*0.0016"
        );
        assert!(
            (s5.deph[1] - (-500.0) * 0.0064).abs() < 1e-9,
            "1: C05 deph[1]=+da*0.0064"
        );
        assert!(
            (s5.deph[2] - 200.0 * 0.0064).abs() < 1e-9,
            "1: C05 deph[2]=+dc*0.0064"
        );
        assert_eq!(s5.iode, 0x123 & 0xff, "1: C05 iode = iodn&0xff (BDS)");
        assert_eq!(s5.iod[0], 3, "1: C05 iod[0]=iodcorr");
        assert!((s5.udi[0] - 96.0).abs() < 1e-9, "1: C05 udi[0]=96.0");
        assert_eq!(s5.ura, (2 << 3) | 5, "1: C05 ura=(cls<<3)|val");
        assert_eq!(s5.update, 1, "1: C05 update flag set");
        assert!(s5.t0[0].sec != 0, "1: C05 orbit t0[0] set");
        assert!(
            (time.timediff(&s5.t0[0]) - 5.0).abs() < 1e-6,
            "1: C05 t0[0] latency 5 s: {}",
            time.timediff(&s5.t0[0])
        );
        let s9 = &b2b.ssr[(bds9 - 1) as usize];
        assert_eq!(s9.iode, 0xAB, "1: C09 iode = iodn&0xff (BDS)");
        assert!(s9.t0[1].sec == 0, "1: C09 clock t0[1] absent before MT4");
    }
    /* MT4: clock for masked sats */
    let mut i = begin_msg(&mut m, B2B_MT_CLOCK);
    i = put_head(&mut m, i, tod, 1);
    setbitu(&mut m, i, 4, 2);
    i += 4;
    setbitu(&mut m, i, 5, 0);
    i += 5;
    let c0v = [2000, -1500, 750];
    for k in 0..23 {
        setbitu(&mut m, i, 3, 3);
        i += 3;
        setbits(&mut m, i, 15, if k < 3 { c0v[k] } else { 0 });
        i += 15;
    }
    finish_msg(&mut m);
    let ret = b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    assert_eq!(ret, 10, "1: MT4 returns 10 (clock updated)");
    {
        let s5 = &b2b.ssr[(bds5 - 1) as usize];
        assert!(
            (s5.dclk[0] - (-2000.0 * 0.0016)).abs() < 1e-9,
            "1: C05 dclk[0]=-c0*0.0016"
        );
        assert_eq!(s5.iod[1], 3, "1: C05 iod[1]=iodcorr");
        assert!((s5.udi[1] - 12.0).abs() < 1e-9, "1: C05 udi[1]=12.0");
        assert!(s5.t0[1].sec != 0, "1: C05 clock t0[1] now set");
        assert_eq!(s5.iod[0], s5.iod[1], "1: C05 iod[0]==iod[1] (gate passes)");
        let s9 = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            (s9.dclk[0] - (-(-1500.0) * 0.0016)).abs() < 1e-9,
            "1: C09 dclk[0] (neg c0)"
        );
        assert_eq!(
            b2b.ssr[(gps3 - 1) as usize].iod[1],
            3,
            "1: G03 clock iod[1] stored"
        );
    }
    /* MT3: BDS code biases for C05 */
    let mut i = begin_msg(&mut m, B2B_MT_CBIAS);
    i = put_head(&mut m, i, tod, 1);
    setbitu(&mut m, i, 5, 1);
    i += 5;
    setbitu(&mut m, i, 9, 5);
    i += 9;
    setbitu(&mut m, i, 4, 2);
    i += 4;
    setbitu(&mut m, i, 4, 0);
    i += 4;
    setbits(&mut m, i, 12, 100);
    i += 12;
    setbitu(&mut m, i, 4, 12);
    i += 4;
    setbits(&mut m, i, 12, -50);
    finish_msg(&mut m);
    let ret = b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    assert_eq!(ret, 10, "1: MT3 returns 10 (cbias updated)");
    let s5 = &b2b.ssr[(bds5 - 1) as usize];
    const CODE_L2I: usize = 40;
    const CODE_L6I: usize = 42;
    assert!(
        (s5.cbias[CODE_L2I - 1] - (-100.0 * 0.017) as f32).abs() < 1e-5,
        "1: C05 cbias L2I=-dcb*0.017: {}",
        s5.cbias[CODE_L2I - 1]
    );
    assert_eq!(s5.vcbias[CODE_L2I - 1], 1, "1: C05 vcbias L2I set");
    assert!(
        (s5.cbias[CODE_L6I - 1] - (-(-50.0) * 0.017) as f32).abs() < 1e-5,
        "1: C05 cbias L6I (neg dcb)"
    );
    assert!((s5.udi[4] - 86400.0).abs() < 1e-9, "1: C05 udi[4]=86400.0");
}

#[test]
fn golden_b2b_errors_and_gates() {
    serial!();
    let (time, tod) = reception();
    let bds5 = satno(SYS_CMP, 5);
    /* 2: CRC error */
    {
        let mut b2b = B2b::default();
        let mut m = [0u8; B2B_MSG_BYTES];
        let mut i = begin_msg(&mut m, B2B_MT_MASK);
        i = put_head(&mut m, i, tod, 1);
        setbitu(&mut m, i, 4, 2);
        i += 4;
        setbitu(&mut m, i + 4, 1, 1);
        finish_msg(&mut m);
        m[10] ^= 0x01;
        assert_eq!(
            b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
            -1,
            "2: CRC error returns -1"
        );
        assert!(!b2b.mask.valid, "2: mask not populated on CRC error");
        assert_eq!(b2b.iodssr, -1, "2: iodssr untouched on CRC error");
    }
    /* 3: null */
    {
        let mut b2b = B2b::default();
        let mut m = [0u8; B2B_MSG_BYTES];
        begin_msg(&mut m, B2B_MT_NULL);
        assert_eq!(
            b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
            0,
            "3: MT63 null returns 0"
        );
        assert!(
            !b2b.mask.valid && b2b.iodssr == -1,
            "3: no state after null"
        );
    }
    /* 4: iodssr mismatch */
    {
        let mut b2b = B2b::default();
        let mut m = [0u8; B2B_MSG_BYTES];
        let mut i = begin_msg(&mut m, B2B_MT_MASK);
        i = put_head(&mut m, i, tod, 1);
        setbitu(&mut m, i, 4, 2);
        i += 4;
        setbitu(&mut m, i + 4, 1, 1);
        finish_msg(&mut m);
        b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
        let mut i = begin_msg(&mut m, B2B_MT_ORBIT);
        i = put_head(&mut m, i, tod, 2); /* mismatched */
        put_orb(&mut m, i, 5, 0x100, 3, 1000, 0, 0, 0, 0);
        finish_msg(&mut m);
        assert_eq!(
            b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
            0,
            "4: MT2 with wrong iodssr returns 0"
        );
        assert!(
            b2b.ssr[(bds5 - 1) as usize].t0[0].sec == 0,
            "4: no orbit stored on iodssr mismatch"
        );
    }
    /* 5: iodp mismatch */
    {
        let mut b2b = B2b::default();
        let mut m = [0u8; B2B_MSG_BYTES];
        let mut i = begin_msg(&mut m, B2B_MT_MASK);
        i = put_head(&mut m, i, tod, 1);
        setbitu(&mut m, i, 4, 2);
        i += 4;
        setbitu(&mut m, i + 4, 1, 1);
        finish_msg(&mut m);
        b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
        let mut i = begin_msg(&mut m, B2B_MT_CLOCK);
        i = put_head(&mut m, i, tod, 1);
        setbitu(&mut m, i, 4, 7); /* mismatched */
        i += 4;
        setbitu(&mut m, i, 5, 0);
        i += 5;
        for _ in 0..23 {
            setbitu(&mut m, i, 3, 3);
            i += 3;
            setbits(&mut m, i, 15, 1000);
            i += 15;
        }
        finish_msg(&mut m);
        assert_eq!(
            b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
            0,
            "5: MT4 with wrong iodp returns 0"
        );
        assert!(
            b2b.ssr[(bds5 - 1) as usize].t0[1].sec == 0,
            "5: no clock stored on iodp mismatch"
        );
    }
    /* 7: MT4 before any MT1 */
    {
        let mut b2b = B2b::default();
        let mut m = [0u8; B2B_MSG_BYTES];
        make_clock_c09(&mut m, tod, 1, 2);
        assert_eq!(
            b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
            0,
            "7: MT4 before any MT1 returns 0"
        );
        assert!(
            b2b.ssr[(bds5 - 1) as usize].t0[1].sec == 0,
            "7: no clock stored without mask"
        );
    }
}

#[test]
fn golden_b2b_invalid_sentinels() {
    serial!();
    let (time, tod) = reception();
    let bds5 = satno(SYS_CMP, 5);
    let mut b2b = B2b::default();
    let mut m = [0u8; B2B_MSG_BYTES];
    let mut i = begin_msg(&mut m, B2B_MT_MASK);
    i = put_head(&mut m, i, tod, 1);
    setbitu(&mut m, i, 4, 2);
    i += 4;
    setbitu(&mut m, i + 4, 1, 1);
    finish_msg(&mut m);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    let mut i = begin_msg(&mut m, B2B_MT_ORBIT);
    i = put_head(&mut m, i, tod, 1);
    put_orb(&mut m, i, 5, 0x100, 3, 1000, 100, 100, 0, 0);
    finish_msg(&mut m);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    let mut i = begin_msg(&mut m, B2B_MT_CLOCK);
    i = put_head(&mut m, i, tod, 1);
    setbitu(&mut m, i, 4, 2);
    i += 4;
    setbitu(&mut m, i, 5, 0);
    i += 5;
    for k in 0..23 {
        setbitu(&mut m, i, 3, 3);
        i += 3;
        setbits(&mut m, i, 15, if k == 0 { 500 } else { 0 });
        i += 15;
    }
    finish_msg(&mut m);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    assert!(
        b2b.ssr[(bds5 - 1) as usize].t0[0].sec != 0,
        "6: orbit t0[0] set before clear"
    );
    assert!(
        b2b.ssr[(bds5 - 1) as usize].t0[1].sec != 0,
        "6: clock t0[1] set before clear"
    );
    /* MT2 radial = -16384 sentinel -> clears orbit */
    let mut i = begin_msg(&mut m, B2B_MT_ORBIT);
    i = put_head(&mut m, i, tod, 1);
    put_orb(&mut m, i, 5, 0x100, 3, -16384, 0, 0, 0, 0);
    finish_msg(&mut m);
    assert_eq!(
        b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
        10,
        "6: MT2 sentinel still returns 10"
    );
    assert!(
        b2b.ssr[(bds5 - 1) as usize].t0[0].sec == 0,
        "6: radial=-16384 clears orbit t0[0]"
    );
    /* MT4 c0 = -16383 sentinel -> clears clock */
    let mut i = begin_msg(&mut m, B2B_MT_CLOCK);
    i = put_head(&mut m, i, tod, 1);
    setbitu(&mut m, i, 4, 2);
    i += 4;
    setbitu(&mut m, i, 5, 0);
    i += 5;
    for k in 0..23 {
        setbitu(&mut m, i, 3, 3);
        i += 3;
        setbits(&mut m, i, 15, if k == 0 { -16383 } else { 0 });
        i += 15;
    }
    finish_msg(&mut m);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    assert!(
        b2b.ssr[(bds5 - 1) as usize].t0[1].sec == 0,
        "6: c0=-16383 clears clock t0[1]"
    );
}

#[test]
fn golden_b2b_signs_and_biascodes() {
    serial!();
    let (time, tod) = reception();
    let bds9 = satno(SYS_CMP, 9);
    let mut b2b = B2b::default();
    let mut m = [0u8; B2B_MSG_BYTES];
    make_mask_c09(&mut m, tod, 1, 2);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    /* 8: negative values */
    let mut i = begin_msg(&mut m, B2B_MT_ORBIT);
    i = put_head(&mut m, i, tod, 1);
    put_orb(&mut m, i, 9, 0x055, 3, -1234, -777, -321, 0, 0);
    finish_msg(&mut m);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    {
        let s = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            (s.deph[0] - (-1234.0 * 0.0016)).abs() < 1e-9,
            "8: deph[0] negative radial"
        );
        assert!(
            (s.deph[1] - (-777.0 * 0.0064)).abs() < 1e-9,
            "8: deph[1] negative along"
        );
        assert!(
            (s.deph[2] - (-321.0 * 0.0064)).abs() < 1e-9,
            "8: deph[2] negative cross"
        );
        assert!(
            s.deph[0] < 0.0 && s.deph[1] < 0.0 && s.deph[2] < 0.0,
            "8: all deph negative"
        );
    }
    /* negative c0 */
    let mut i = begin_msg(&mut m, B2B_MT_CLOCK);
    i = put_head(&mut m, i, tod, 1);
    setbitu(&mut m, i, 4, 2);
    i += 4;
    setbitu(&mut m, i, 5, 0);
    i += 5;
    for k in 0..23 {
        setbitu(&mut m, i, 3, 3);
        i += 3;
        setbits(&mut m, i, 15, if k == 0 { -2222 } else { 0 });
        i += 15;
    }
    finish_msg(&mut m);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    {
        let s = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            (s.dclk[0] - (-(-2222.0) * 0.0016)).abs() < 1e-9,
            "8: dclk negative c0 -> positive"
        );
        assert!(s.dclk[0] > 0.0, "8: dclk sign reversed");
    }
    make_cbias_c09(&mut m, tod, 1, -333);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    const CODE_L2I: u8 = 40;
    {
        let s = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            (s.cbias[(CODE_L2I - 1) as usize] - (-(-333.0) * 0.017) as f32).abs() < 1e-5,
            "8: cbias negative dcb -> positive"
        );
        assert!(
            s.cbias[(CODE_L2I - 1) as usize] > 0.0,
            "8: cbias sign reversed"
        );
    }
    /* 9: bias code selection */
    const CODE_L1C: u8 = 1;
    const CODE_L1P: u8 = 2;
    const CODE_L1W: u8 = 3;
    const CODE_L1B: u8 = 11;
    const CODE_L1X: u8 = 12;
    const CODE_L2C: u8 = 14;
    const CODE_L2P: u8 = 19;
    const CODE_L2W: u8 = 20;
    const CODE_L2X: u8 = 18;
    const CODE_L2Q: u8 = 41;
    const CODE_L5Q: u8 = 25;
    const CODE_L5X: u8 = 26;
    const CODE_L6C: u8 = 32;
    const CODE_L6X: u8 = 33;
    const CODE_L6I: u8 = 42;
    const CODE_L7P: u8 = 62;
    const CODE_L7Z: u8 = 63;
    const CODE_L8X: u8 = 39;
    assert_eq!(
        b2b_sel_biascode(SYS_CMP, CODE_L2I),
        CODE_L2I,
        "9: BDS L2I exact"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_CMP, CODE_L2Q),
        CODE_L2I,
        "9: BDS L2Q->L2I fallback"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_CMP, CODE_L1X),
        CODE_L1P,
        "9: BDS L1X->L1P fallback"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_CMP, CODE_L6X),
        CODE_L6I,
        "9: BDS L6X->L6I fallback"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_CMP, CODE_L7Z),
        CODE_L7P,
        "9: BDS L7Z->L7P fallback"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GPS, CODE_L1C),
        CODE_L1C,
        "9: GPS L1C exact"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GPS, CODE_L1W),
        CODE_L1P,
        "9: GPS L1W->L1P fallback"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GPS, CODE_L2X),
        CODE_L2X,
        "9: GPS L2X exact"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GPS, CODE_L2W),
        0,
        "9: GPS L2W unmapped -> CODE_NONE"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GAL, CODE_L1B),
        CODE_L1B,
        "9: GAL L1B exact"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GAL, CODE_L1X),
        CODE_L1C,
        "9: GAL L1X->L1C fallback"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GAL, CODE_L5X),
        CODE_L5Q,
        "9: GAL L5X->L5Q fallback"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GAL, CODE_L6X),
        CODE_L6C,
        "9: GAL L6X->L6C fallback"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GAL, CODE_L8X),
        0,
        "9: GAL L8X unmapped -> CODE_NONE"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GLO, CODE_L1C),
        CODE_L1C,
        "9: GLO L1C exact"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GLO, CODE_L2C),
        CODE_L2C,
        "9: GLO L2C exact"
    );
    assert_eq!(
        b2b_sel_biascode(SYS_GLO, CODE_L2P),
        0,
        "9: GLO L2P unmapped -> CODE_NONE"
    );
}

#[test]
fn golden_b2b_slot_cursor_and_geo() {
    serial!();
    let (time, tod) = reception();
    let bds9 = satno(SYS_CMP, 9);
    let mut b2b = B2b::default();
    let mut m = [0u8; B2B_MSG_BYTES];
    make_mask_c09(&mut m, tod, 1, 2);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    /* 10: out-of-range slot keeps the cursor aligned */
    let mut i = begin_msg(&mut m, B2B_MT_ORBIT);
    i = put_head(&mut m, i, tod, 1);
    i = put_orb(&mut m, i, 255, 0x100, 3, 999, 999, 999, 0, 0); /* unsupported slot */
    put_orb(&mut m, i, 9, 0x055, 3, 1600, 0, 0, 0, 0);
    finish_msg(&mut m);
    assert_eq!(
        b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
        10,
        "10: MT2 with out-of-range slot still returns 10"
    );
    assert!(
        b2b.ssr[(bds9 - 1) as usize].t0[0].sec != 0,
        "10: valid block after skipped slot decoded"
    );
    assert!(
        (b2b.ssr[(bds9 - 1) as usize].deph[0] - 1600.0 * 0.0016).abs() < 1e-9,
        "10: cursor aligned -> C09 deph correct"
    );
    assert_eq!(
        b2b.ssr[(bds9 - 1) as usize].iode,
        0x55,
        "10: C09 iode correct (cursor aligned)"
    );
    /* 11: GEO source filtering honors set_bdsgeo() */
    assert!(
        set_bdsgeo(None) == 4 && is_bdsgeo(1) && is_bdsgeo(4) && !is_bdsgeo(5) && !is_bdsgeo(59),
        "11: default GEO C01-C04"
    );
    let mut b2b = B2b::default();
    let mut o = [0u8; B2B_MSG_BYTES];
    make_orbit_c09(&mut o, tod, 1);
    b2b_input_msg(&mut b2b, 33, &m, time); /* MEO C33: B-CNAV3, must be ignored */
    assert!(
        b2b_input_msg(&mut b2b, 33, &o, time) == 0 && b2b.ssr[(bds9 - 1) as usize].t0[0].sec == 0,
        "11: MEO C33 ignored"
    );
    assert!(
        b2b_input_msg(&mut b2b, 60, &o, time) == 0 && b2b.ssr[(bds9 - 1) as usize].t0[0].sec == 0,
        "11: C60 not in default GEO list"
    );
    make_mask_c09(&mut m, tod, 1, 2);
    b2b_input_msg(&mut b2b, 4, &m, time);
    assert_eq!(
        b2b_input_msg(&mut b2b, 4, &o, time),
        10,
        "11: GEO C04 decodes"
    );
    assert!(
        set_bdsgeo(Some("C59-C62")) == 4 && is_bdsgeo(59) && is_bdsgeo(62) && !is_bdsgeo(1),
        "11: custom GEO list"
    );
    let mut b2b = B2b::default();
    make_mask_c09(&mut m, tod, 1, 2);
    b2b_input_msg(&mut b2b, 60, &m, time);
    assert_eq!(
        b2b_input_msg(&mut b2b, 60, &o, time),
        10,
        "11: C60 decodes when listed"
    );
    assert!(
        set_bdsgeo(Some("C59-C99")) == -1 && is_bdsgeo(1) && !is_bdsgeo(59),
        "11: invalid list falls back to C01-C04"
    );
    set_bdsgeo(None);
}

#[test]
fn golden_b2b_iodssr_clear() {
    serial!();
    let (time, tod) = reception();
    let bds9 = satno(SYS_CMP, 9);
    const CODE_L2I: usize = 40;
    let mut b2b = B2b::default();
    let mut m = [0u8; B2B_MSG_BYTES];
    make_mask_c09(&mut m, tod, 1, 2);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    make_orbit_c09(&mut m, tod, 1);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    make_clock_c09(&mut m, tod, 1, 2);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    make_cbias_c09(&mut m, tod, 1, 100);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    {
        let s9 = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            s9.t0[0].sec != 0
                && s9.t0[1].sec != 0
                && s9.vcbias[CODE_L2I - 1] != 0
                && s9.vendor == SSR_VENDOR_B2B,
            "13: corrections staged"
        );
    }
    b2b.ssr[(bds9 - 1) as usize].update = 0; /* simulated consumer copy */
    make_mask_c09(&mut m, tod, 1, 2); /* same IOD SSR: nothing cleared */
    assert_eq!(
        b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
        0,
        "13: repeated MT1 returns 0"
    );
    {
        let s9 = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            s9.t0[0].sec != 0 && s9.t0[1].sec != 0 && s9.update == 0,
            "13: repeated MT1 keeps the corrections"
        );
    }
    make_mask_c09(&mut m, tod, 2, 2); /* IOD SSR 1 -> 2 */
    assert_eq!(
        b2b_input_msg(&mut b2b, GEO_PRN, &m, time),
        10,
        "13: MT1 with a new IOD SSR returns 10 (publish the clear)"
    );
    {
        let s9 = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            s9.t0[0].sec == 0
                && s9.t0[1].sec == 0
                && s9.t0[4].sec == 0
                && s9.vcbias[CODE_L2I - 1] == 0,
            "13: corrections cleared on IOD SSR change"
        );
        assert!(
            s9.update != 0 && s9.iod[0] == s9.iod[1],
            "13: cleared entry is flagged for the copy"
        );
    }
    make_orbit_c09(&mut m, tod, 2);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    {
        let s9 = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            s9.t0[0].sec != 0 && s9.t0[1].sec == 0,
            "13: new orbit does not pair with the old clock"
        );
    }
    /* 14: withdrawn bias */
    let mut b2b = B2b::default();
    make_mask_c09(&mut m, tod, 1, 2);
    b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
    for dnu in [-2048, -2047] {
        make_cbias_c09(&mut m, tod, 1, 100);
        let r100 = b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
        println!(
            "stage100 ret={r100} iodssr={} vcbias={}",
            b2b.iodssr,
            b2b.ssr[(bds9 - 1) as usize].vcbias[CODE_L2I - 1]
        );
        b2b.ssr[(bds9 - 1) as usize].update = 0; /* simulated consumer copy */
        make_cbias_c09(&mut m, tod, 1, dnu);
        let ret = b2b_input_msg(&mut b2b, GEO_PRN, &m, time);
        let s9 = &b2b.ssr[(bds9 - 1) as usize];
        assert!(
            ret == 10
                && s9.update != 0
                && s9.vcbias[CODE_L2I - 1] == 0
                && s9.cbias[CODE_L2I - 1] == 0.0,
            "14: bias {dnu} withdrawn ret={ret} upd={} vc={} cb={}",
            s9.update,
            s9.vcbias[CODE_L2I - 1],
            s9.cbias[CODE_L2I - 1]
        );
    }
}

#[test]
fn golden_b2b_source_lock() {
    serial!();
    let (time, tod) = reception();
    let bds9 = satno(SYS_CMP, 9);
    let t5 = time.timadd(5.0);
    let t20 = time.timadd(20.0);
    let mut b2b = B2b::default();
    let mut m = [0u8; B2B_MSG_BYTES];
    /* no source before a mask */
    make_orbit_c09(&mut m, tod, 1);
    b2b_input_msg(&mut b2b, 1, &m, time);
    assert_eq!(b2b.src_prn, 0, "15: no source before a mask");
    make_mask_c09(&mut m, tod, 1, 2);
    b2b_input_msg(&mut b2b, 1, &m, time);
    assert!(
        b2b.src_prn == 1 && b2b.iodssr == 1,
        "15: C01 taken on its mask"
    );
    make_mask_c09(&mut m, tod, 2, 2); /* C04 stream, IOD SSR 2 */
    b2b_input_msg(&mut b2b, 4, &m, t5);
    make_clock_c09(&mut m, tod, 2, 2);
    b2b_input_msg(&mut b2b, 4, &m, t5);
    assert!(
        b2b.src_prn == 1 && b2b.iodssr == 1 && b2b.ssr[(bds9 - 1) as usize].t0[1].sec == 0,
        "15: interleaved C04 frames ignored"
    );
    make_orbit_c09(&mut m, tod, 1);
    assert!(
        b2b_input_msg(&mut b2b, 1, &m, t5) == 10 && b2b.ssr[(bds9 - 1) as usize].t0[0].sec != 0,
        "15: C01 orbit still decoded"
    );
    make_clock_c09(&mut m, tod, 2, 2);
    assert!(
        b2b_input_msg(&mut b2b, 4, &m, t20) == 0 && b2b.src_prn == 1,
        "15: C01 silent 15 s: no switch on a clock"
    );
    make_mask_c09(&mut m, tod, 2, 2);
    b2b_input_msg(&mut b2b, 4, &m, t20);
    assert!(
        b2b.src_prn == 4 && b2b.iodssr == 2 && b2b.ssr[(bds9 - 1) as usize].t0[0].sec == 0,
        "15: switch on the C04 mask clears corrections"
    );
}
