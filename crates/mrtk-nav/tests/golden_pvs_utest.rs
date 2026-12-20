//! fidelity: utest_pvs.c sections 1-5 — SouthPAN PVS MT32 decode + .sbs round
//! trip. Deferral (ledger-noted): section 6 (satpos SSR-ECEF consumer) and
//! section 7 (resolve_correction signal config) belong to the positioning
//! consumer lane

use mrtk_nav::has::Ssr;
use mrtk_nav::sbas::*;

const WEEK: i32 = 2380;
const TOW: i32 = 370845;
const SYS_GPS: i32 = 1;
const SYS_GAL: i32 = 8;

fn satno(sys: i32, prn: i32) -> i32 {
    mrtk_nav::b2b::satno(sys, prn)
}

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

#[derive(Clone, Copy)]
struct Mt32 {
    slot: i32,
    iodn: i32,
    dx: i32,
    dy: i32,
    dz: i32,
    db: i32,
    dxd: i32,
    dyd: i32,
    dzd: i32,
    dbd: i32,
    td16: i32,
}

fn make_mt32(f: &Mt32, prn: i32, band: u8) -> SbsMsg {
    let mut m = SbsMsg {
        week: WEEK,
        tow: TOW,
        prn,
        band,
        msg: [0; 29],
    };
    let mut i = 0usize;
    setbitu(&mut m.msg, i, 4, 0xA);
    i += 4;
    setbitu(&mut m.msg, i, 6, 32);
    i += 6;
    setbitu(&mut m.msg, i, 8, f.slot as u32);
    i += 8;
    setbitu(&mut m.msg, i, 10, f.iodn as u32);
    i += 10;
    setbits(&mut m.msg, i, 11, f.dx);
    setbits(&mut m.msg, i + 11, 11, f.dy);
    setbits(&mut m.msg, i + 22, 11, f.dz);
    setbits(&mut m.msg, i + 33, 12, f.db);
    i += 45;
    setbits(&mut m.msg, i, 8, f.dxd);
    setbits(&mut m.msg, i + 8, 8, f.dyd);
    setbits(&mut m.msg, i + 16, 8, f.dzd);
    setbits(&mut m.msg, i + 24, 9, f.dbd);
    setbitu(&mut m.msg, i + 33, 13, f.td16 as u32);
    m
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn fresh_ssr_ch() -> Vec<Ssr> {
    vec![Ssr::default(); 231]
}

#[test]
fn golden_pvs_mt32_decode() {
    let g18 = satno(SYS_GPS, 18);
    let e12 = satno(SYS_GAL, 12);
    let trcv = mrtk_core::time::Gtime::gpst(WEEK, TOW as f64);
    let mut ssr_ch0 = fresh_ssr_ch();
    /* 1: GPS MT32, odd tD/16 */
    let f = Mt32 {
        slot: 18,
        iodn: 0x31D,
        dx: 19,
        dy: -21,
        dz: 27,
        db: 65,
        dxd: -3,
        dyd: 1,
        dzd: 2,
        dbd: -5,
        td16: 1577,
    };
    let m = make_mt32(&f, 122, SBS_BAND_L5);
    assert_eq!(sbsmsgtype(&m), 32, "1: L5 type at bit 4");
    assert_eq!(sbsupdatepvs(&m, &mut ssr_ch0), g18, "1: G18 updated");
    let ssr = &ssr_ch0[(g18 - 1) as usize];
    assert!(
        near(ssr.deph[0], 19.0 * 0.0625, 1e-12)
            && near(ssr.deph[1], -21.0 * 0.0625, 1e-12)
            && near(ssr.deph[2], 27.0 * 0.0625, 1e-12),
        "1: dpos 0.0625 m"
    );
    assert!(near(ssr.dclk[0], 65.0 * 0.03125, 1e-12), "1: dB 0.03125 m");
    assert!(
        near(ssr.ddeph[0], -3.0 / 2048.0, 1e-15)
            && near(ssr.ddeph[1], 1.0 / 2048.0, 1e-15)
            && near(ssr.ddeph[2], 2.0 / 2048.0, 1e-15),
        "1: dvel 2^-11 m/s"
    );
    assert!(
        near(ssr.dclk[1], -5.0 / 4096.0, 1e-15),
        "1: dB rate 2^-12 m/s"
    );
    assert_eq!(ssr.iode, 0x31D & 0xFF, "1: GPS IODN (IODC) -> IODE");
    assert!(
        ssr.t0[0].timediff(&trcv) == 0.0 && ssr.t0[1].timediff(&trcv) == 0.0,
        "1: t0 = reception"
    );
    assert!(ssr.udi[0] == 0.0 && ssr.udi[1] == 0.0, "1: udi 0");
    assert_eq!(ssr.iod[0], ssr.iod[1], "1: iod[0] == iod[1]");
    assert!(
        ssr.vendor == SSR_VENDOR_PVS && ssr.update == 1,
        "1: vendor PVS, update"
    );
    /* 2: even tD/16, slot 0, GLONASS/BDS slots not used */
    let dx = ssr_ch0[(g18 - 1) as usize].deph[0];
    let mut f = Mt32 {
        slot: 18,
        iodn: 29,
        dx: 1,
        dy: 1,
        dz: 1,
        db: 1,
        dxd: 0,
        dyd: 0,
        dzd: 0,
        dbd: 0,
        td16: 1578,
    };
    let m = make_mt32(&f, 122, SBS_BAND_L5);
    assert!(
        sbsupdatepvs(&m, &mut ssr_ch0) == 0 && ssr_ch0[(g18 - 1) as usize].deph[0] == dx,
        "2: even tD/16 not used"
    );
    f.td16 = 1579;
    f.slot = 0;
    let m = make_mt32(&f, 122, SBS_BAND_L5);
    assert_eq!(sbsupdatepvs(&m, &mut ssr_ch0), 0, "2: slot 0 not used");
    f.slot = 40; /* GLONASS */
    let m = make_mt32(&f, 122, SBS_BAND_L5);
    assert_eq!(
        sbsupdatepvs(&m, &mut ssr_ch0),
        0,
        "2: GLONASS slot not used"
    );
    f.slot = 170; /* BDS */
    let m = make_mt32(&f, 122, SBS_BAND_L5);
    assert_eq!(sbsupdatepvs(&m, &mut ssr_ch0), 0, "2: BDS slot not used");
    /* 3: Galileo slot — full 10-bit IODnav */
    let f = Mt32 {
        slot: 86,
        iodn: 0x2A5,
        dx: -1,
        dy: 0,
        dz: 0,
        db: -2,
        dxd: 0,
        dyd: 0,
        dzd: 0,
        dbd: 0,
        td16: 1,
    };
    let m = make_mt32(&f, 122, SBS_BAND_L5);
    assert_eq!(sbsupdatepvs(&m, &mut ssr_ch0), e12, "3: slot 86 -> E12");
    let ssr = &ssr_ch0[(e12 - 1) as usize];
    assert_eq!(ssr.iode, 0x2A5, "3: Galileo IODnav 10 bits");
    assert!(
        near(ssr.deph[0], -0.0625, 1e-12) && near(ssr.dclk[0], -2.0 * 0.03125, 1e-12),
        "3: negative values"
    );
    /* 4: PRN other than 122 and L1 frames not used; sbsupdatecorr ignores L5 */
    let f = Mt32 {
        slot: 18,
        iodn: 29,
        dx: 1,
        dy: 1,
        dz: 1,
        db: 1,
        dxd: 0,
        dyd: 0,
        dzd: 0,
        dbd: 0,
        td16: 1579,
    };
    let dx = ssr_ch0[(g18 - 1) as usize].deph[0];
    let m = make_mt32(&f, 130, SBS_BAND_L5);
    assert!(
        sbsupdatepvs(&m, &mut ssr_ch0) == 0 && ssr_ch0[(g18 - 1) as usize].deph[0] == dx,
        "4: PRN 130 MT32 not used"
    );
    let m = make_mt32(&f, 122, SBS_BAND_L1);
    assert_eq!(sbsupdatepvs(&m, &mut ssr_ch0), 0, "4: L1 frame not used");
    let m = make_mt32(&f, 122, SBS_BAND_L5);
    assert_eq!(
        sbsupdatecorr(&m, &mut ssr_ch0),
        -1,
        "4: sbsupdatecorr ignores L5"
    );
}

#[test]
fn golden_pvs_sbs_roundtrip() {
    let file = std::env::temp_dir().join(format!("utest_pvs_{}.sbs", std::process::id()));
    let file = file.to_str().unwrap().to_string();
    let f = Mt32 {
        slot: 18,
        iodn: 29,
        dx: 1,
        dy: 2,
        dz: 3,
        db: 4,
        dxd: 0,
        dyd: 0,
        dzd: 0,
        dbd: 0,
        td16: 1579,
    };
    /* L1 MT25 frame */
    let mut l1 = SbsMsg {
        week: WEEK,
        tow: TOW + 1,
        prn: 122,
        band: SBS_BAND_L1,
        msg: [0; 29],
    };
    setbitu(&mut l1.msg, 0, 8, 0x53);
    setbitu(&mut l1.msg, 8, 6, 25);
    /* L5 MT0 with bits 4-13 zero: both type fields read 0 */
    let mut l5mt0 = SbsMsg {
        week: WEEK,
        tow: TOW + 2,
        prn: 122,
        band: SBS_BAND_L5,
        msg: [0; 29],
    };
    setbitu(&mut l5mt0.msg, 0, 4, 0x3);
    setbitu(&mut l5mt0.msg, 16, 8, 0xFF);
    /* L1 MT0 */
    let mut l1mt0 = l1.clone();
    l1mt0.tow = TOW + 3;
    setbitu(&mut l1mt0.msg, 0, 8, 0x9A);
    setbitu(&mut l1mt0.msg, 8, 6, 0);
    let m = make_mt32(&f, 122, SBS_BAND_L5);
    let mut out = String::new();
    out.push_str(&sbsoutmsg(&m));
    out.push_str(&sbsoutmsg(&l1));
    out.push_str(&sbsoutmsg(&l5mt0));
    out.push_str(&sbsoutmsg(&l1mt0));
    std::fs::write(&file, &out).unwrap();
    let first = out.lines().next().unwrap();
    assert!(
        first.contains(" 122 32 : A8"),
        "5: L5 type column 32: {first:?}"
    );
    let mut sbs = Sbs::default();
    sbsreadmsg(&file, 0, &mut sbs);
    assert_eq!(sbs.n(), 4, "5: four messages read, got {}", sbs.n());
    if sbs.n() == 4 {
        assert!(
            sbs.msgs[0].band == SBS_BAND_L5 && sbs.msgs[0].msg == m.msg,
            "5: L5 frame + band"
        );
        assert!(
            sbs.msgs[1].band == SBS_BAND_L1 && sbsmsgtype(&sbs.msgs[1]) == 25,
            "5: L1 frame stays L1"
        );
        assert!(
            sbs.msgs[2].band == SBS_BAND_L5 && sbsmsgtype(&sbs.msgs[2]) == 0,
            "5: L5 MT0 (bits 4-13 zero) is L5"
        );
        assert!(
            sbs.msgs[3].band == SBS_BAND_L1 && sbsmsgtype(&sbs.msgs[3]) == 0,
            "5: L1 MT0 stays L1"
        );
    }
    std::fs::remove_file(&file).ok();
}
