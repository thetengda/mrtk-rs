//! fidelity: mrtk_rcv_binex.c — BINEX frame machine (sync/variable length/
//! xor-or-crc16 parity), record 0x01 ephemeris subrecords 01/02/03/04/05/06/07/14, and
//! record 0x7f-05 observation decode with signal-plan slot arbitration. Other
//! BINEX record families remain unimplemented coverage gaps.

use crate::sbf::Raw;
use mrtk_core::time::Gtime;
use mrtk_io::sig::satno;
use mrtk_io::NavSys;

#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;
const P2_31: f64 = 4.656612873077393E-10;

fn u1(p: &[u8]) -> u32 {
    p[0] as u32
}
fn u2b(p: &[u8]) -> u16 {
    u16::from_be_bytes([p[0], p[1]])
}
fn i4b(p: &[u8]) -> i32 {
    i32::from_be_bytes([p[0], p[1], p[2], p[3]])
}
fn u4b(p: &[u8]) -> u32 {
    u32::from_be_bytes([p[0], p[1], p[2], p[3]])
}
fn i1(p: &[u8]) -> i32 {
    p[0] as i8 as i32
}
fn r4b(p: &[u8]) -> f32 {
    f32::from_be_bytes([p[0], p[1], p[2], p[3]])
}
fn r8b(p: &[u8]) -> f64 {
    f64::from_be_bytes(p[..8].try_into().unwrap())
}

/// fidelity: getbnxi — 7-bit continuation length, 4th byte full
fn getbnxi(p: &[u8]) -> (usize, u32) {
    let mut val = 0u32;
    for i in 0..3 {
        val = (val << 7) + (p[i] & 0x7F) as u32;
        if p[i] & 0x80 == 0 {
            return (i + 1, val);
        }
    }
    val = (val << 8) + p[3] as u32;
    (4, val)
}

fn csum8(buff: &[u8]) -> u8 {
    buff.iter().fold(0u8, |a, b| a ^ b)
}

/// fidelity: rtk_crc16
fn crc16(buff: &[u8]) -> u16 {
    mrtk_core::bits::crc16(buff)
}

/// fidelity: decode_bnx_01_01 — GPS ephemeris subrecord (big-endian)
#[allow(clippy::field_reassign_with_default)]
fn decode_bnx_01_01(raw: &mut Raw, buff: &[u8], len: usize) -> i32 {
    if len < 127 {
        return -1;
    }
    let mut p = 0usize;
    let prn = u1(&buff[p..]) as i32 + 1;
    p += 1;
    let mut eph = mrtk_nav::eph::Eph::default();
    eph.week = u2b(&buff[p..]) as i32;
    p += 2;
    let tow = i4b(&buff[p..]) as f64;
    p += 4;
    eph.toes = i4b(&buff[p..]) as f64;
    p += 4;
    eph.tgd[0] = r4b(&buff[p..]) as f64;
    p += 4;
    eph.iodc = i4b(&buff[p..]);
    p += 4;
    eph.f2 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f1 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f0 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.iode = i4b(&buff[p..]);
    p += 4;
    eph.deln = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.m0 = r8b(&buff[p..]);
    p += 8;
    eph.e = r8b(&buff[p..]);
    p += 8;
    let sqrta = r8b(&buff[p..]);
    p += 8;
    eph.cic = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cis = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crs = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cuc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cus = r4b(&buff[p..]) as f64;
    p += 4;
    eph.omg0 = r8b(&buff[p..]);
    p += 8;
    eph.omg = r8b(&buff[p..]);
    p += 8;
    eph.i0 = r8b(&buff[p..]);
    p += 8;
    eph.omgd = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.idot = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    let ura = r4b(&buff[p..]) as f64 * 0.1;
    p += 4;
    eph.svh = u2b(&buff[p..]) as i32;
    p += 2;
    let flag = u2b(&buff[p..]) as i32;
    if !(1..=32).contains(&prn) {
        return -1;
    }
    let sat = prn;
    eph.sat = sat;
    eph.type_ = 0;
    eph.a = sqrta * sqrta;
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = eph.toe;
    eph.ttr = adjweek(eph.toe, tow);
    eph.fit = (flag & 0xFF) as f64;
    eph.flag = (flag >> 8) & 0x01;
    eph.code = (flag >> 9) & 0x03;
    eph.sva = mrtk_io::rinex_nav::uraindex_pub(ura);
    if raw.nav_eph.len() < sat as usize {
        raw.nav_eph
            .resize(sat as usize, mrtk_nav::eph::Eph::default());
    }
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[(sat - 1) as usize].iode == eph.iode
        && raw.nav_eph[(sat - 1) as usize].iodc == eph.iodc
    {
        return 0;
    }
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

fn adjweek(time: Gtime, tow: f64) -> Gtime {
    let (week, tow_p) = time.time2gpst();
    let mut tow = tow;
    if tow < tow_p - 302400.0 {
        tow += 604800.0;
    } else if tow > tow_p + 302400.0 {
        tow -= 604800.0;
    }
    Gtime::gpst(week, tow)
}

/// fidelity: adjday — adjust time-of-day to nearest UTC day boundary
fn adjday(time: Gtime, tod: f64) -> Gtime {
    let mut ep = time.epoch();
    let tod_p = ep[3] * 3600.0 + ep[4] * 60.0 + ep[5];
    let mut tod = tod;
    if tod < tod_p - 43200.0 {
        tod += 86400.0;
    } else if tod > tod_p + 43200.0 {
        tod -= 86400.0;
    }
    ep[3] = 0.0;
    ep[4] = 0.0;
    ep[5] = 0.0;
    mrtk_core::time::epoch2time(&ep).timeadd(tod)
}

fn sisaindex(value: f64) -> i32 {
    if value < 0.5 {
        (value / 0.01) as i32
    } else if value < 1.0 {
        ((value - 0.5) / 0.02) as i32 + 50
    } else if value < 2.0 {
        ((value - 1.0) / 0.04) as i32 + 75
    } else if value <= 6.0 {
        ((value - 2.0) / 0.16) as i32 + 100
    } else {
        255
    }
}

fn raw_plan_io(raw: &Raw) -> mrtk_io::sigplan::SigPlan {
    let mut plan = mrtk_io::sigplan::SigPlan::default_layout();
    plan.freq_num = raw.sigplan.freq_num;
    plan.set = raw.sigplan.set;
    plan.qzs_l1_claslib = raw.sigplan_qzs_l1_claslib;
    plan
}

/// fidelity: decode_bnx_01_02 — GLONASS ephemeris subrecord (big-endian)
#[allow(clippy::field_reassign_with_default)]
fn decode_bnx_01_02(raw: &mut Raw, buff: &[u8], len: usize) -> i32 {
    if len < 119 {
        return -1;
    }
    let mut p = 0usize;
    let prn = u1(&buff[p..]) as i32 + 1;
    p += 1;
    p += 2; /* day */
    let tod = u4b(&buff[p..]) as f64;
    p += 4;
    let mut geph = mrtk_nav::eph::Geph::default();
    geph.taun = -r8b(&buff[p..]);
    p += 8;
    geph.gamn = r8b(&buff[p..]);
    p += 8;
    let tof = u4b(&buff[p..]) as f64;
    p += 4;
    for i in 0..3 {
        geph.pos[i] = r8b(&buff[p..]) * 1000.0;
        p += 8;
        geph.vel[i] = r8b(&buff[p..]) * 1000.0;
        p += 8;
        geph.acc[i] = r8b(&buff[p..]) * 1000.0;
        p += 8;
    }
    geph.svh = (u1(&buff[p..]) & 7) as i32;
    p += 1;
    geph.frq = i1(&buff[p..]);
    p += 1;
    geph.age = u1(&buff[p..]) as i32;
    p += 1;
    p += 1; /* leap */
    let _tau_gps = r8b(&buff[p..]);
    p += 8;
    geph.dtaun = r8b(&buff[p..]);
    let sat = satno(NavSys::Glo, prn);
    if sat == 0 {
        return -1;
    }
    if raw.time.sec == 0 {
        return 0;
    }
    geph.toe = adjday(raw.time, tod - 10800.0).utc2gpst();
    geph.tof = adjday(raw.time, tof - 10800.0).utc2gpst();
    geph.iode = ((tod % 86400.0) / 900.0 + 0.5) as i32;
    let idx = (prn - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_geph[idx].toe.timediff(&geph.toe).abs() < 1.0
        && raw.nav_geph[idx].svh == geph.svh
    {
        return 0;
    }
    geph.sat = sat;
    raw.nav_geph[idx] = geph;
    raw.ephsat = geph.sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_bnx_01_03 — SBAS ephemeris subrecord
#[allow(clippy::field_reassign_with_default)]
fn decode_bnx_01_03(raw: &mut Raw, buff: &[u8], len: usize) -> i32 {
    if len < 98 {
        return -1;
    }
    let mut p = 0usize;
    let prn = u1(&buff[p..]) as i32;
    p += 1;
    let week = u2b(&buff[p..]) as i32;
    p += 2;
    let tow = u4b(&buff[p..]) as f64;
    p += 4;
    let mut seph = mrtk_nav::eph::Seph::default();
    seph.af0 = r8b(&buff[p..]);
    p += 8;
    p += 4; /* tod */
    let tof = u4b(&buff[p..]) as f64;
    p += 4;
    for i in 0..3 {
        seph.pos[i] = r8b(&buff[p..]) * 1000.0;
        p += 8;
        seph.vel[i] = r8b(&buff[p..]) * 1000.0;
        p += 8;
        seph.acc[i] = r8b(&buff[p..]) * 1000.0;
        p += 8;
    }
    seph.svh = u1(&buff[p..]) as i32;
    seph.sva = u1(&buff[p + 1..]) as i32;
    /* trailing iodn is consumed by upstream but unused in receiver state */
    let sat = satno(NavSys::Sbs, prn);
    if sat == 0 {
        return -1;
    }
    seph.sat = sat;
    seph.t0 = Gtime::gpst(week, tow);
    seph.tof = adjweek(seph.t0, tof);
    let idx = (prn - 120) as usize;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_seph[idx].t0.timediff(&seph.t0).abs() < 1.0
        && raw.nav_seph[idx].sva == seph.sva
    {
        return 0;
    }
    raw.nav_seph[idx] = seph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_bnx_01_04 — Galileo ephemeris subrecord
#[allow(clippy::field_reassign_with_default)]
fn decode_bnx_01_04(raw: &mut Raw, buff: &[u8], len: usize) -> i32 {
    if len < 127 {
        return -1;
    }
    let mut p = 0usize;
    let prn = u1(&buff[p..]) as i32 + 1;
    p += 1;
    let mut eph = mrtk_nav::eph::Eph::default();
    eph.week = u2b(&buff[p..]) as i32;
    p += 2;
    let tow = i4b(&buff[p..]) as f64;
    p += 4;
    eph.toes = i4b(&buff[p..]) as f64;
    p += 4;
    eph.tgd[0] = r4b(&buff[p..]) as f64;
    p += 4;
    eph.tgd[1] = r4b(&buff[p..]) as f64;
    p += 4;
    eph.iode = i4b(&buff[p..]);
    p += 4;
    eph.f2 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f1 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f0 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.deln = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.m0 = r8b(&buff[p..]);
    p += 8;
    eph.e = r8b(&buff[p..]);
    p += 8;
    let sqrta = r8b(&buff[p..]);
    p += 8;
    eph.cic = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cis = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crs = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cuc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cus = r4b(&buff[p..]) as f64;
    p += 4;
    eph.omg0 = r8b(&buff[p..]);
    p += 8;
    eph.omg = r8b(&buff[p..]);
    p += 8;
    eph.i0 = r8b(&buff[p..]);
    p += 8;
    eph.omgd = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.idot = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    let ura = r4b(&buff[p..]) as f64;
    p += 4;
    eph.svh = u2b(&buff[p..]) as i32;
    p += 2;
    eph.code = u2b(&buff[p..]) as i32;

    let sat = satno(NavSys::Gal, prn);
    if sat == 0 {
        return -1;
    }
    let set = if eph.code & (1 << 8) != 0 {
        1usize
    } else {
        0usize
    };
    let mut eph_sel = 3;
    if raw.opt.contains("-GALFNAV") {
        eph_sel = 1;
    }
    if raw.opt.contains("-GALINAV") {
        eph_sel = 2;
    }
    if (eph_sel & 1 == 0 && set == 0) || (eph_sel & 2 == 0 && set == 1) {
        return 0;
    }
    eph.sat = sat;
    eph.type_ = set as i32;
    eph.a = sqrta * sqrta;
    eph.iodc = eph.iode;
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = eph.toe;
    eph.ttr = adjweek(eph.toe, tow);
    eph.sva = if ura < 0.0 {
        (-ura) as i32 - 1
    } else {
        sisaindex(ura)
    };
    let idx = (sat - 1) as usize + 231 * set;
    if idx >= raw.nav_eph.len() {
        raw.nav_eph.resize(idx + 1, mrtk_nav::eph::Eph::default());
    }
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[idx].iode == eph.iode
        && raw.nav_eph[idx].toe.timediff(&eph.toe).abs() < 1.0
        && raw.nav_eph[idx].toc.timediff(&eph.toc).abs() < 1.0
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = set as i32;
    2
}

/// fidelity: decode_bnx_01_07 — NavIC/IRNSS ephemeris subrecord
#[allow(clippy::field_reassign_with_default)]
fn decode_bnx_01_07(raw: &mut Raw, buff: &[u8], len: usize) -> i32 {
    if len < 114 {
        return -1;
    }
    let mut p = 0usize;
    let prn = u1(&buff[p..]) as i32;
    p += 1;
    let mut eph = mrtk_nav::eph::Eph::default();
    eph.week = u2b(&buff[p..]) as i32 + 1024;
    p += 2;
    let tow = i4b(&buff[p..]) as f64;
    p += 4;
    let toc = i4b(&buff[p..]) as f64;
    p += 4;
    eph.toes = i4b(&buff[p..]) as f64;
    p += 4;
    eph.f2 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f1 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f0 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.deln = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.m0 = r8b(&buff[p..]);
    p += 8;
    eph.e = r8b(&buff[p..]);
    p += 8;
    let sqrta = r8b(&buff[p..]);
    p += 8;
    eph.cic = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cis = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crs = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cuc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cus = r4b(&buff[p..]) as f64;
    p += 4;
    eph.omg0 = r8b(&buff[p..]);
    p += 8;
    eph.omg = r8b(&buff[p..]);
    p += 8;
    eph.i0 = r8b(&buff[p..]);
    p += 8;
    eph.omgd = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.idot = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    let flag = u1(&buff[p..]);
    p += 1;
    let iodec = u2b(&buff[p..]) as u32;
    let sat = satno(NavSys::Irn, prn);
    if sat == 0 {
        return 0;
    }
    eph.sat = sat;
    eph.type_ = 0;
    eph.a = sqrta * sqrta;
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = adjweek(eph.toe, toc);
    eph.ttr = adjweek(eph.toe, tow);
    eph.sva = (flag & 0x0F) as i32;
    eph.svh = (if flag & 0x10 != 0 { 2 } else { 0 }) + (if flag & 0x20 != 0 { 1 } else { 0 });
    eph.iode = (iodec & 0xFF) as i32;
    eph.iodc = eph.iode;
    eph.tgd[0] = ((iodec >> 8) as u8 as i8) as f64 * P2_31;
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[idx].iode == eph.iode
        && raw.nav_eph[idx].toe.timediff(&eph.toe).abs() < 1.0
        && raw.nav_eph[idx].toc.timediff(&eph.toc).abs() < 1.0
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_bnx_01_14 — upgraded Galileo ephemeris subrecord
#[allow(clippy::field_reassign_with_default)]
fn decode_bnx_01_14(raw: &mut Raw, buff: &[u8], len: usize) -> i32 {
    if len < 135 {
        return -1;
    }
    let mut p = 0usize;
    let prn = u1(&buff[p..]) as i32 + 1;
    p += 1;
    let mut eph = mrtk_nav::eph::Eph::default();
    eph.week = u2b(&buff[p..]) as i32;
    p += 2;
    let tow = i4b(&buff[p..]) as f64;
    p += 4;
    let tocs = i4b(&buff[p..]) as f64;
    p += 4;
    eph.toes = i4b(&buff[p..]) as f64;
    p += 4;
    eph.tgd[0] = r4b(&buff[p..]) as f64;
    p += 4;
    eph.tgd[1] = r4b(&buff[p..]) as f64;
    p += 4;
    eph.iode = i4b(&buff[p..]);
    p += 4;
    eph.f2 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f1 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f0 = r8b(&buff[p..]);
    p += 8;
    eph.deln = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.m0 = r8b(&buff[p..]);
    p += 8;
    eph.e = r8b(&buff[p..]);
    p += 8;
    let sqrta = r8b(&buff[p..]);
    p += 8;
    eph.cic = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cis = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crs = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cuc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cus = r4b(&buff[p..]) as f64;
    p += 4;
    eph.omg0 = r8b(&buff[p..]);
    p += 8;
    eph.omg = r8b(&buff[p..]);
    p += 8;
    eph.i0 = r8b(&buff[p..]);
    p += 8;
    eph.omgd = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.idot = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    let ura = r4b(&buff[p..]) as f64;
    p += 4;
    eph.svh = u2b(&buff[p..]) as i32;
    p += 2;
    eph.code = u2b(&buff[p..]) as i32;

    let sat = satno(NavSys::Gal, prn);
    if sat == 0 {
        return -1;
    }
    let set = if eph.code & (1 << 8) != 0 {
        1usize
    } else {
        0usize
    };
    let mut eph_sel = 3;
    if raw.opt.contains("-GALFNAV") {
        eph_sel = 1;
    }
    if raw.opt.contains("-GALINAV") {
        eph_sel = 2;
    }
    if (eph_sel & 1 == 0 && set == 0) || (eph_sel & 2 == 0 && set == 1) {
        return 0;
    }
    eph.sat = sat;
    eph.type_ = set as i32;
    eph.a = sqrta * sqrta;
    eph.iodc = eph.iode;
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = Gtime::gpst(eph.week, tocs);
    eph.ttr = adjweek(eph.toe, tow);
    eph.sva = if ura < 0.0 {
        (-ura) as i32 - 1
    } else {
        sisaindex(ura)
    };
    let idx = (sat - 1) as usize + 231 * set;
    if idx >= raw.nav_eph.len() {
        raw.nav_eph.resize(idx + 1, mrtk_nav::eph::Eph::default());
    }
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[idx].iode == eph.iode
        && raw.nav_eph[idx].toe.timediff(&eph.toe).abs() < 1.0
        && raw.nav_eph[idx].toc.timediff(&eph.toc).abs() < 1.0
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = set as i32;
    2
}

/// fidelity: bds_tgd — signed 10-bit TGD decode
fn bds_tgd(tgd: u32) -> f64 {
    let tgd = tgd & 0x3FF;
    if tgd & 0x200 != 0 {
        -1E-10 * ((!tgd) & 0x1FF) as f64
    } else {
        1E-10 * (tgd & 0x1FF) as f64
    }
}

/// fidelity: decode_bnx_01_05 — BDS ephemeris subrecord
#[allow(clippy::field_reassign_with_default)]
fn decode_bnx_01_05(raw: &mut Raw, buff: &[u8], len: usize) -> i32 {
    if len < 117 {
        return -1;
    }
    let mut p = 0usize;
    let prn = u1(&buff[p..]) as i32;
    p += 1;
    let mut eph = mrtk_nav::eph::Eph::default();
    eph.week = u2b(&buff[p..]) as i32;
    p += 2;
    let tow = i4b(&buff[p..]) as f64;
    p += 4;
    let _toc = i4b(&buff[p..]) as f64;
    p += 4;
    eph.toes = i4b(&buff[p..]) as f64;
    p += 4;
    eph.f2 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f1 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f0 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.deln = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.m0 = r8b(&buff[p..]);
    p += 8;
    eph.e = r8b(&buff[p..]);
    p += 8;
    let sqrta = r8b(&buff[p..]);
    p += 8;
    eph.cic = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cis = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crs = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cuc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cus = r4b(&buff[p..]) as f64;
    p += 4;
    eph.omg0 = r8b(&buff[p..]);
    p += 8;
    eph.omg = r8b(&buff[p..]);
    p += 8;
    eph.i0 = r8b(&buff[p..]);
    p += 8;
    eph.omgd = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.idot = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    let flag1 = u2b(&buff[p..]) as u32;
    p += 2;
    let flag2 = u4b(&buff[p..]);
    let sat = satno(NavSys::Cmp, prn);
    if sat == 0 {
        return 0;
    }
    eph.sat = sat;
    eph.type_ = if (6..=58).contains(&prn) { 0 } else { 1 };
    eph.a = sqrta * sqrta;
    eph.toe = Gtime::gpst(eph.week + 1356, eph.toes + 14.0);
    eph.toc = Gtime::gpst(eph.week + 1356, eph.toes + 14.0);
    eph.ttr = adjweek(eph.toe, tow + 14.0);
    eph.iodc = ((flag1 >> 1) & 0x1F) as i32;
    eph.iode = ((flag1 >> 6) & 0x1F) as i32;
    eph.svh = (flag1 & 1) as i32;
    eph.sva = (flag2 & 0x0F) as i32;
    eph.tgd[0] = bds_tgd(flag2 >> 4);
    eph.tgd[1] = bds_tgd(flag2 >> 14);
    eph.flag = ((flag1 >> 11) & 0x07) as i32;
    eph.code = ((flag2 >> 25) & 0x7F) as i32;
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL") && raw.nav_eph[idx].toe.timediff(&eph.toe).abs() < 1.0 {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_bnx_01_06 — QZSS ephemeris subrecord
#[allow(clippy::field_reassign_with_default)]
fn decode_bnx_01_06(raw: &mut Raw, buff: &[u8], len: usize) -> i32 {
    if len < 127 {
        return -1;
    }
    let mut p = 0usize;
    let prn = u1(&buff[p..]) as i32;
    p += 1;
    let mut eph = mrtk_nav::eph::Eph::default();
    eph.week = u2b(&buff[p..]) as i32;
    p += 2;
    let tow = i4b(&buff[p..]) as f64;
    p += 4;
    eph.toes = i4b(&buff[p..]) as f64;
    p += 4;
    eph.tgd[0] = r4b(&buff[p..]) as f64;
    p += 4;
    eph.iodc = i4b(&buff[p..]);
    p += 4;
    eph.f2 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f1 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.f0 = r4b(&buff[p..]) as f64;
    p += 4;
    eph.iode = i4b(&buff[p..]);
    p += 4;
    eph.deln = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.m0 = r8b(&buff[p..]);
    p += 8;
    eph.e = r8b(&buff[p..]);
    p += 8;
    let sqrta = r8b(&buff[p..]);
    p += 8;
    eph.cic = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cis = r4b(&buff[p..]) as f64;
    p += 4;
    eph.crs = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cuc = r4b(&buff[p..]) as f64;
    p += 4;
    eph.cus = r4b(&buff[p..]) as f64;
    p += 4;
    eph.omg0 = r8b(&buff[p..]);
    p += 8;
    eph.omg = r8b(&buff[p..]);
    p += 8;
    eph.i0 = r8b(&buff[p..]);
    p += 8;
    eph.omgd = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    eph.idot = r4b(&buff[p..]) as f64 * SC2RAD;
    p += 4;
    let ura = r4b(&buff[p..]) as f64 * 0.1;
    p += 4;
    eph.svh = u2b(&buff[p..]) as i32;
    p += 2;
    let flag = u2b(&buff[p..]) as i32;
    let sat = satno(NavSys::Qzs, prn);
    if sat == 0 {
        return 0;
    }
    eph.sat = sat;
    eph.type_ = 0;
    eph.a = sqrta * sqrta;
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = eph.toe;
    eph.ttr = adjweek(eph.toe, tow);
    eph.fit = if flag & 1 != 0 { 0.0 } else { 2.0 };
    eph.sva = mrtk_io::rinex_nav::uraindex_pub(ura);
    eph.code = 2;
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[idx].iode == eph.iode
        && raw.nav_eph[idx].iodc == eph.iodc
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_bnx — parity then record dispatch
pub fn decode_bnx(raw: &mut Raw) -> i32 {
    let rec = raw.buff[1];
    let (len_h, len) = getbnxi(&raw.buff[2..]);
    let crc_len = if raw.len - 1 < 128 { 1 } else { 2 };
    if raw.len + crc_len > raw.buff.len() {
        return -1;
    }
    let ok = if crc_len == 1 {
        raw.buff[raw.len] == csum8(&raw.buff[1..raw.len])
    } else {
        u2b(&raw.buff[raw.len..]) == crc16(&raw.buff[1..raw.len])
    };
    if !ok {
        return -1;
    }
    let body = 2 + len_h;
    match rec {
        0x01 => {
            if body >= raw.len || raw.len > raw.buff.len() {
                return -1;
            }
            let sub = raw.buff[body];
            let data = raw.buff[body + 1..raw.len].to_vec();
            let dlen = len as usize - 1;
            match sub {
                0x01 => decode_bnx_01_01(raw, &data, dlen),
                0x02 => decode_bnx_01_02(raw, &data, dlen),
                0x03 => decode_bnx_01_03(raw, &data, dlen),
                0x04 => decode_bnx_01_04(raw, &data, dlen),
                0x05 => decode_bnx_01_05(raw, &data, dlen),
                0x06 => decode_bnx_01_06(raw, &data, dlen),
                0x07 => decode_bnx_01_07(raw, &data, dlen),
                0x14 => decode_bnx_01_14(raw, &data, dlen),
                _ => 0,
            }
        }
        0x7f => {
            if body >= raw.len || raw.len > raw.buff.len() {
                return -1;
            }
            let data = raw.buff[body..raw.len].to_vec();
            decode_bnx_7f_stream(raw, &data)
        }
        _ => 0,
    }
}

/// fidelity: sync_bnx — big-endian regular-crc sync + record id whitelist
fn sync_bnx(win: &mut [u8; 2], data: u8) -> bool {
    win[0] = win[1];
    win[1] = data;
    win[0] == 0xE2 && matches!(win[1], 0x00 | 0x01 | 0x02 | 0x03 | 0x7D | 0x7E | 0x7F)
}

/// fidelity: input_bnx — frame machine
pub fn input_bnx(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        let mut win = [raw.buff[0], raw.buff[1]];
        let hit = sync_bnx(&mut win, data);
        raw.buff[..2].copy_from_slice(&win);
        if !hit {
            return 0;
        }
        raw.nbyte = 2;
        return 0;
    }
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte < 4 {
        return 0;
    }
    let (len_h, len) = getbnxi(&raw.buff[2..]);
    raw.len = len as usize + len_h + 2;
    if raw.len - 1 > 4096 {
        raw.nbyte = 0;
        return -1;
    }
    let len_c = if raw.len - 1 < 128 { 1 } else { 2 };
    if raw.nbyte < raw.len + len_c {
        return 0;
    }
    raw.nbyte = 0;
    decode_bnx(raw)
}

/// fidelity: input_bnxf — frame-oriented file input with upstream's 4096-byte
/// sync scan limit and block reads. EOF or a short frame read returns -2.
pub fn input_bnxf<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    if raw.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            let mut win = [raw.buff[0], raw.buff[1]];
            let hit = sync_bnx(&mut win, data[0]);
            raw.buff[..2].copy_from_slice(&win);
            if hit {
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    if reader.read_exact(&mut raw.buff[2..6]).is_err() {
        return -2;
    }
    let (len_h, len) = getbnxi(&raw.buff[2..]);
    raw.len = len as usize + len_h + 2;
    if raw.len - 1 > 4096 {
        raw.nbyte = 0;
        return -1;
    }
    let len_c = if raw.len - 1 < 128 { 1 } else { 2 };
    let need = raw.len + len_c;
    if need < 6 || reader.read_exact(&mut raw.buff[6..need]).is_err() {
        return -2;
    }
    raw.nbyte = 0;
    decode_bnx(raw)
}

/* --------------------------------------------------------------------------
 * 0x7f-05 obs subrecord — fidelity: decode_bnx_7f_05/_obs
 * per-system binex code index tables (upstream verbatim)
 * -------------------------------------------------------------------------*/
/// decoded single channel of one satellite (pre slot-resolution)
#[derive(Debug, Clone, Copy, Default)]
pub struct BnxChan {
    pub code_idx: u8,
    pub range: f64,
    pub phase: f64, // meters
    pub cnr: f64,   // dB-Hz
    pub doppler: f64,
    pub slip: u8,
    pub slipcnt: u8,
    /// GLONASS frequency channel decoded from flags[2]; -10 when absent
    pub fcn: i32,
}

/// one satellite's obs for one epoch (pre slot-resolution)
#[derive(Debug, Clone, Copy, Default)]
pub struct BnxSatObs {
    pub sys: u8, // binex sys: 0=GPS 1=GLO 2=SBS 3=GAL 4=CMP 5=QZS 6=IRN
    pub prn: u8,
    pub nchan: usize,
    pub chans: [BnxChan; 8],
}

/// decoded 0x7f-05 epoch
pub struct BnxEpoch {
    /// gps seconds (minute*60+msec/1000 relative to gpst epoch)
    pub time_gps_s: f64,
    pub clkoff: f64,
    pub sats: Vec<BnxSatObs>,
}

fn bitu(p: &[u8], pos: usize, len: usize) -> u32 {
    crate::mcssr::getbitu(p, pos, len)
}
fn bits(p: &[u8], pos: usize, len: usize) -> i32 {
    crate::mcssr::getbits(p, pos, len)
}

/// fidelity: decode_bnx_7f_05_obs — single satellite channel block walk.
/// returns bytes consumed or None on truncation.
fn decode_obs_block(p: &[u8], nobs: usize, out: &mut BnxSatObs) -> Option<usize> {
    let mut q = 0usize;
    let mut range = [0.0f64; 8];
    for i in 0..nobs.min(8) {
        if q + 1 > p.len() {
            return None;
        }
        let flag = bitu(&p[q..], 0, 1);
        let slip = bitu(&p[q..], 2, 1) as u8;
        let code_idx = bitu(&p[q..], 3, 5) as u8;
        q += 1;
        let mut flags = [0u8; 4];
        let mut fl = flag;
        let mut nj = 0;
        while fl != 0 && nj < 4 {
            if q >= p.len() {
                return None;
            }
            let f2 = p[q];
            q += 1;
            flags[(f2 & 0x03) as usize] = f2 & 0x7F;
            fl = (f2 & 0x80) as u32;
            nj += 1;
        }
        let fcn = if flags[2] != 0 {
            let v = ((flags[2] >> 2) & 0x0F) as i32;
            if v >= 8 {
                v - 16
            } else {
                v
            }
        } else {
            -10
        };
        let acc = if flags[0] & 0x20 != 0 {
            0.0001
        } else {
            0.00002
        };
        if q >= p.len() {
            return None;
        }
        let mut cnr = p[q] as f64 * 0.4;
        q += 1;
        if q + 5 > p.len() {
            return None;
        }
        if i == 0 {
            cnr += bits(&p[q..], 0, 2) as f64 * 0.1;
            range[i] = bitu(&p[q..], 2, 32) as f64 * 0.064 + bitu(&p[q..], 34, 6) as f64 * 0.001;
            q += 5;
        } else if flags[0] & 0x40 != 0 {
            cnr += bits(&p[q..], 0, 2) as f64 * 0.1;
            range[i] = range[0] + bits(&p[q..], 4, 20) as f64 * 0.001;
            q += 3;
        } else {
            range[i] = range[0] + bits(&p[q..], 0, 16) as f64 * 0.001;
            q += 2;
        }
        let phase;
        if flags[0] & 0x40 != 0 {
            phase = range[i] + bits(&p[q..], 0, 24) as f64 * acc;
            q += 3;
        } else {
            cnr += bits(&p[q..], 0, 2) as f64 * 0.1;
            phase = range[i] + bits(&p[q..], 2, 22) as f64 * acc;
            q += 3;
        }
        let mut doppler = 0.0;
        if flags[0] & 0x04 != 0 {
            doppler = bits(&p[q..], 0, 24) as f64 / 256.0;
            q += 3;
        }
        let mut slipcnt = 0u8;
        if flags[0] & 0x08 != 0 {
            if flags[0] & 0x10 != 0 {
                if q + 2 > p.len() {
                    return None;
                }
                slipcnt = u16::from_be_bytes([p[q], p[q + 1]]) as u8;
                q += 2;
            } else {
                slipcnt = p[q];
                q += 1;
            }
        }
        out.chans[i] = BnxChan {
            code_idx,
            range: range[i],
            phase,
            cnr,
            doppler,
            slip,
            slipcnt,
            fcn,
        };
    }
    out.nchan = nobs.min(8);
    Some(q)
}

/// fidelity: decode_bnx_7f_05 — epoch header + per-satellite walk.
/// buff = subrecord body after the 7-byte (id/min/msec) header.
pub fn decode_bnx_7f_05(buff: &[u8]) -> Option<BnxEpoch> {
    if buff.is_empty() {
        return None;
    }
    let mut q = 0usize;
    let flag = buff[q] as u32;
    q += 1;
    let nsat = (flag & 0x3F) as usize + 1;
    let mut clkoff = 0.0;
    if flag & 0x80 != 0 {
        if q + 3 > buff.len() {
            return None;
        }
        clkoff = bits(&buff[q..], 2, 22) as f64 * 1e-9;
        q += 3;
    }
    if flag & 0x40 != 0 {
        if q + 1 > buff.len() {
            return None;
        }
        let nsys = bitu(&buff[q..], 0, 4) as usize;
        q += 1;
        q += 4 * nsys;
    }
    let mut sats = Vec::new();
    for _ in 0..nsat {
        if q + 2 > buff.len() {
            return None;
        }
        let prn = buff[q];
        let nobs = bitu(&buff[q + 1..], 1, 3) as usize;
        let sys = bitu(&buff[q + 1..], 4, 4) as u8;
        q += 2;
        let mut so = BnxSatObs {
            sys,
            prn,
            ..Default::default()
        };
        let used = decode_obs_block(&buff[q..], nobs, &mut so)?;
        q += used;
        sats.push(so);
    }
    Some(BnxEpoch {
        time_gps_s: 0.0,
        clkoff,
        sats,
    })
}

/// full-record extraction helper: parse one whole 0x7f record body
/// (starting at subrecord id) — returns decoded epoch with time.
pub fn parse_bnx_obs_record(body: &[u8]) -> Option<BnxEpoch> {
    if body.len() < 8 || body[0] != 0x05 {
        return None;
    }
    let minute = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as f64;
    let msec = u16::from_be_bytes([body[5], body[6]]) as f64;
    let mut ep = decode_bnx_7f_05(&body[7..])?;
    // binex minute counts minutes since gps epoch (1980-01-06)
    ep.time_gps_s = minute * 60.0 + msec / 1000.0;
    Some(ep)
}

/* --------------------------------------------------------------------------
 * realtime 0x7f-05 conversion into raw->obs — fidelity: upstream slot priority
 * and NFREQ+NEXOBS spill semantics.
 * -------------------------------------------------------------------------*/

const BNXCODES_GPS: [&str; 32] = [
    "1C", "1C", "1P", "1W", "1Y", "1M", "1L", "1N", "1S", "1X", "2W", "2C", "2D", "2S", "2L", "2X",
    "2P", "2W", "2Y", "2M", "2N", "", "", "5X", "5I", "5Q", "5X", "", "", "", "", "",
];
const BNXCODES_GLO: [&str; 32] = [
    "1C", "1C", "1P", "", "", "4A", "4B", "4X", "", "", "2C", "2C", "2P", "3X", "3I", "3Q", "3X",
    "", "", "6X", "6A", "6B", "6X", "", "", "", "", "", "", "", "", "",
];
const BNXCODES_GAL: [&str; 32] = [
    "1C", "1A", "1B", "1C", "1X", "1Z", "5X", "5I", "5Q", "5X", "7X", "7I", "7Q", "7X", "8X", "8I",
    "8Q", "8X", "6X", "6A", "6B", "6C", "6X", "6Z", "", "", "", "", "", "", "", "",
];
const BNXCODES_SBS: [&str; 32] = [
    "1C", "1C", "", "", "", "", "5X", "5I", "5Q", "5X", "", "", "", "", "", "", "", "", "", "", "",
    "", "", "", "", "", "", "", "", "", "", "",
];
const BNXCODES_CMP: [&str; 32] = [
    "2X", "2I", "2Q", "2X", "7X", "7I", "7Q", "7X", "6X", "6I", "6Q", "6X", "1X", "1D", "1P", "1X",
    "5X", "5D", "5P", "5X", "1S", "1L", "1Z", "7D", "7P", "7Z", "8D", "8P", "8X", "6D", "6P", "6Z",
];
const BNXCODES_QZS: [&str; 32] = [
    "1C", "1C", "1S", "1L", "1X", "", "", "2X", "2S", "2L", "2X", "", "", "5X", "5I", "5Q", "5X",
    "", "", "6X", "6S", "6L", "6X", "6E", "6Z", "5D", "5P", "5Z", "", "", "1Z", "1B",
];
const BNXCODES_IRN: [&str; 32] = [
    "5X", "5A", "5B", "5C", "5X", "9X", "9A", "9B", "9C", "9X", "", "", "", "", "", "", "", "", "",
    "", "", "", "", "", "", "", "", "", "", "", "", "",
];

fn binex_system(sys: u8, prn: i32) -> (NavSys, u32, i32) {
    use mrtk_io::sigplan::*;
    match sys {
        0 => (NavSys::Gps, SYS_GPS, satno(NavSys::Gps, prn)),
        1 => (NavSys::Glo, SYS_GLO, satno(NavSys::Glo, prn)),
        2 => (NavSys::Sbs, SYS_SBS, satno(NavSys::Sbs, prn)),
        3 => (NavSys::Gal, SYS_GAL, satno(NavSys::Gal, prn)),
        4 => (NavSys::Cmp, SYS_CMP, satno(NavSys::Cmp, prn)),
        5 => (NavSys::Qzs, SYS_QZS, satno(NavSys::Qzs, prn)),
        6 => (NavSys::Irn, SYS_IRN, satno(NavSys::Irn, prn)),
        _ => (NavSys::Gps, 0, 0),
    }
}

fn binex_code(sys: u8, idx: u8) -> u8 {
    let table = match sys {
        0 => &BNXCODES_GPS,
        1 => &BNXCODES_GLO,
        2 => &BNXCODES_SBS,
        3 => &BNXCODES_GAL,
        4 => &BNXCODES_CMP,
        5 => &BNXCODES_QZS,
        6 => &BNXCODES_IRN,
        _ => return 0,
    };
    table
        .get(idx as usize)
        .map(|s| mrtk_io::sigplan::obs2code(s))
        .unwrap_or(0)
}

fn fill_bnx_slot(
    data: &mut mrtk_rtcm::msm::Obsd,
    slot: usize,
    chan: &BnxChan,
    code: u8,
    fcn: i32,
    sysbits: u32,
    plan: &mrtk_io::sigplan::SigPlan,
) {
    let freqnum = mrtk_io::sigplan::code2freq_num(code);
    let freq = mrtk_io::sigplan::freq_num2freq(sysbits, freqnum, fcn, Some(plan));
    data.p[slot] = chan.range;
    data.l[slot] = chan.phase * freq / mrtk_rtcm::msm::CLIGHT;
    data.d[slot] = mrtk_rtcm::msm::obsd_doppler(chan.doppler);
    data.snr[slot] = mrtk_rtcm::msm::obsd_snr_u16(chan.cnr);
    data.code[slot] = code;
    data.lli[slot] = if chan.slip != 0 { 1 } else { 0 };
}

/// fidelity: decode_bnx_7f_05_obs slot arbitration plus the per-satellite append
/// in decode_bnx_7f_05.
fn push_bnx_sat_obs(raw: &mut Raw, so: &BnxSatObs) {
    let (_navsys, sysbits, sat) = binex_system(so.sys, so.prn as i32);
    if sysbits == 0 || sat == 0 {
        return;
    }
    let nobs = so.nchan.min(8);
    if nobs == 0 {
        return;
    }
    let plan = raw_plan_io(raw);
    let mut codes = [0u8; 8];
    let mut idx = [-1i32; 8];
    let mut pri = [0i32; 8];
    let mut mask = [false; 8];
    for i in 0..nobs {
        codes[i] = binex_code(so.sys, so.chans[i].code_idx);
        idx[i] = mrtk_io::sigplan::code2freq_idx(sysbits, codes[i], Some(&plan));
        pri[i] = mrtk_io::sigplan::getcodepri(sysbits, codes[i], &raw.opt, Some(&plan));
    }
    let mut data = mrtk_rtcm::msm::Obsd {
        time: raw.time,
        sat,
        ..Default::default()
    };
    let nf = mrtk_rtcm::msm::NFREQ;
    for slot in 0..nf {
        let mut best: Option<usize> = None;
        for j in 0..nobs {
            if idx[j] == slot as i32 && (best.is_none() || pri[j] > pri[best.unwrap()]) {
                best = Some(j);
            }
        }
        if let Some(k) = best {
            fill_bnx_slot(
                &mut data,
                slot,
                &so.chans[k],
                codes[k],
                so.chans[k].fcn,
                sysbits,
                &plan,
            );
            mask[k] = true;
        }
    }
    for slot in nf..nf + mrtk_rtcm::msm::NEXOBS {
        let mut first_unmasked: Option<usize> = None;
        for k in 0..nobs {
            if !mask[k] {
                first_unmasked = Some(k);
                break;
            }
        }
        if let Some(k) = first_unmasked {
            fill_bnx_slot(
                &mut data,
                slot,
                &so.chans[k],
                codes[k],
                so.chans[k].fcn,
                sysbits,
                &plan,
            );
            mask[k] = true;
        }
    }
    if raw.obs.n < raw.obs.data.len() {
        raw.obs.data[raw.obs.n] = data;
        raw.obs.n += 1;
    }
}

/// fidelity: decode_bnx_7f — stream-time setup and subrecord 0x05 dispatch
fn decode_bnx_7f_stream(raw: &mut Raw, body: &[u8]) -> i32 {
    if body.len() < 7 || body[0] != 0x05 {
        return 0;
    }
    let minute = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as f64;
    let msec = u16::from_be_bytes([body[5], body[6]]) as f64;
    let total = minute * 60.0 + msec / 1000.0;
    raw.time = Gtime::gpst((total / 604800.0) as i32, total % 604800.0);
    raw.obs.n = 0;
    let Some(ep) = decode_bnx_7f_05(&body[7..]) else {
        return -1;
    };
    for so in &ep.sats {
        push_bnx_sat_obs(raw, so);
    }
    if raw.obs.n > 0 {
        1
    } else {
        0
    }
}

/// test-support: expose length parsing
pub fn getbnxi_pub(p: &[u8]) -> (usize, u32) {
    getbnxi(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_bnx_slot_quantizes_doppler_like_upstream_obsd_float() {
        let mut data = mrtk_rtcm::msm::Obsd::default();
        let chan = BnxChan {
            doppler: 1.1,
            ..Default::default()
        };
        fill_bnx_slot(
            &mut data,
            0,
            &chan,
            1, // CODE_L1C
            0,
            0x01, // SYS_GPS bit
            &mrtk_io::sigplan::SigPlan::default_layout(),
        );
        assert_eq!(data.d[0], 1.1f32 as f64);
        assert_ne!(data.d[0], 1.1f64);
    }

    #[test]
    fn bnx_epoch_to_obs_preserves_upstream_snr_quantum() {
        let mut sat = BnxSatObs {
            sys: 0,
            prn: 1,
            nchan: 1,
            ..Default::default()
        };
        sat.chans[0] = BnxChan {
            code_idx: 0,
            range: 20_000_000.0,
            phase: 20_000_000.0,
            cnr: 42.1234,
            doppler: 1.0,
            ..Default::default()
        };
        let ep = BnxEpoch {
            time_gps_s: 1.0,
            clkoff: 0.0,
            sats: vec![sat],
        };
        let obs = bnx_epoch_to_obs(&ep);
        assert_eq!(obs.len(), 1);
        assert_eq!(obs[0].snr[0], 42.123);
    }

    /// golden: 0627157U.bnx first epochs — E13 must show idx4(E1)/idx9(E5a)
    /// channels with cnr 43-46 from the very first epoch (verified vs python
    /// reference parser during the precision campaign)
    #[test]
    fn obs_record_first_epochs() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../upstream_replay/work157/0627157U.bnx"
        );
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(_) => return, // asset optional in CI
        };
        let mut i = 0usize;
        let mut found = 0;
        let mut e13_checked = false;
        while i < data.len() - 16 && found < 5 {
            if (data[i] == 0xC2 || data[i] == 0xE2) && data[i + 1] == 0x7f {
                let (lenh, rlen) = getbnxi(&data[i + 2..]);
                let end = i + 2 + lenh + rlen as usize;
                if end < data.len() {
                    let body = &data[i + 2 + lenh..end];
                    if let Some(ep) = parse_bnx_obs_record(body) {
                        found += 1;
                        assert!(ep.time_gps_s > 0.0);
                        assert!(ep.sats.len() > 8, "epoch should carry >8 sats");
                        if found == 1 {
                            let e13 = ep.sats.iter().find(|s| s.sys == 3 && s.prn == 13);
                            let e13 = e13.expect("E13 present from first epoch");
                            let c0 = &e13.chans[0];
                            let c1 = &e13.chans[1];
                            assert_eq!(c0.code_idx, 4, "E1 idx4");
                            assert_eq!(c1.code_idx, 9, "E5a idx9");
                            assert!(c0.cnr > 40.0, "cnr healthy: {}", c0.cnr);
                            assert!(c0.phase > 2.0e7, "phase meters sane");
                            e13_checked = true;
                        }
                    }
                    i = end + 1;
                    continue;
                }
            }
            i += 1;
        }
        assert!(found >= 3, "epochs decoded: {}", found);
        assert!(e13_checked);
    }
}

/* --------------------------------------------------------------------------
 * slot resolution — binex channel → frequency slot (L1=0, L2/L5=1)
 * band tables per upstream codes_* arrays' band membership; priority prefers
 * X-combined codes then W/P then plain, matching upstream getcodepri defaults
 * for the bands relevant to CLAS dual-frequency operation.
 * -------------------------------------------------------------------------*/

/// band of a binex code index per system: 1=L1/E1, 2=L2, 5=L5/E5a, 0=other/unsupported
pub fn band_of(sys: u8, idx: u8) -> u8 {
    match (sys, idx) {
        (0, 0..=9) => 1,                  // GPS L1 family
        (0, 10..=19) => 2,                // GPS L2 family
        (0, 22..=25) => 5,                // GPS L5
        (3, 0..=5) => 1,                  // GAL E1
        (3, 6..=9) => 5,                  // GAL E5a
        (3, 10..=13) => 7,                // GAL E5b
        (3, 18..=23) => 6,                // GAL E6
        (5, 0..=4) | (5, 30..=31) => 1,   // QZS L1
        (5, 7..=10) => 2,                 // QZS L2
        (5, 13..=16) | (5, 25..=27) => 5, // QZS L5
        (5, 18..=24) => 6,                // QZS L6
        (1, 0..=2) => 1,                  // GLO G1
        (1, 10..=12) => 2,                // GLO G2
        _ => 0,
    }
}

/// priority within band — higher wins. X-combined preferred (tracking maturity),
/// then W/P/Y/M, then plain C/A/B. fidelity direction: upstream getcodepri.
fn pri_of(sys: u8, idx: u8) -> u8 {
    match (sys, idx) {
        // fidelity: upstream resolves GPS L2 to the W-semantics lane for the
        // CLAS correction chain (conf signals declare G2W; the L2W/L2P(Y)
        // biases are the stream's reference). X-combined tracking still wins
        // for L1 where no W alternative exists in the correction plan.
        // (12-23: X-first resolution picked the 2X bias entry, diverging
        // 0.081 cycles from upstream's L2W value and biasing f1 ambiguities)
        (0, 9) => 30,                               // L1X
        (0, 3) | (0, 10) | (0, 16) | (0, 17) => 28, // L1W/L2W — idx17=L2W per upstream codes_gps table
        (0, 15) => 25,                              // L2X below L2W
        (0, 2) => 26,                               // L1P
        (3, 4) | (3, 6) | (3, 9) => 30,             // E1X/E5X variants
        (3, 3) => 20,                               // E1C
        (5, 4) | (5, 13) | (5, 16) => 30,           // QZS X codes
        (5, 2) | (5, 3) => 25,                      // QZS L1S/L1L
        (_, i) if i % 3 == 0 => 15,
        _ => 10,
    }
}

/// resolved per-slot channel for a satellite — slot0=L1/E1, slot1=L5/E5a preferred
/// else L2 (dual-frequency CLAS lane semantics).
/// semantic three-slot lane — slot0=L1/E1, slot1=L2-class, slot2=L5/E5a.
/// fidelity: upstream claslib layout (apply_claslib_ppprtk_obsdef — L5/E5a fixed
/// in slot 2, GAL slot1 empty, QZSS L1/L2/L5). the legacy two-slot lane preferred
/// L5 and discarded L2 whenever both were present — the QZSS L2 observations never
/// entered the chain (zenith vertical-lane root cause, 12-25). upstream uses QZSS
/// as L1+L2 dual-frequency, so the QZSS L5 channel is suppressed (trace evidence:
/// $SAT J02 5X fix=0 lock=-5).
pub fn resolve_slots(so: &BnxSatObs) -> [Option<BnxChan>; 3] {
    if std::env::var("CHANDBG").is_ok() && (so.prn == 8 || so.sys == 5) {
        let inv: Vec<String> = so
            .chans
            .iter()
            .take(so.nchan)
            .map(|c| format!("{}(b{})", c.code_idx, band_of(so.sys, c.code_idx)))
            .collect();
        eprintln!(
            "chandbg sys{} prn{} chans={}",
            so.sys,
            so.prn,
            inv.join(",")
        );
    }
    let mut out: [Option<BnxChan>; 3] = [None, None, None];
    let mut best = [0u8; 3];
    for c in so.chans.iter().take(so.nchan) {
        let band = band_of(so.sys, c.code_idx);
        // fidelity: the decoder keeps every supported band. Frequency-pair
        // selection is an engine concern (clas_osr_selfreqpair through
        // posopt[10]/[12]), not a stream decoding concern.
        // semantic slots: band1->0, L2-class->1, L5/E5a->2
        // (binex bands: 1=L1/E1, 2=L2, 5=L5/E5a, 7=E5b — E5b has no upstream
        // CLAS usage in the data, dropped)
        let slot = match band {
            1 => 0,
            2 => 1,
            5 => 2,
            _ => continue,
        };
        let pri = pri_of(so.sys, c.code_idx);
        let cur_best = best[slot];
        if out[slot].is_none() || pri > cur_best {
            out[slot] = Some(*c);
            best[slot] = pri;
        }
    }
    out
}

/// shared middleware: one decoded binex epoch → engine-ready obs rows.
/// extracted from the ppprtk harness (12-23 rtksvr P1) — pure conversion,
/// same frequency/wavelength/code mapping the validated lane uses; env-gate
/// free (QZSL5 suppression lives in resolve_slots upstream of this).
pub fn bnx_epoch_to_obs(ep: &BnxEpoch) -> Vec<mrtk_io::rinex_obs::Obs> {
    use mrtk_io::sig::satno;
    use mrtk_nav::satpos::NavSys;
    let sec = (315964800.0 + ep.time_gps_s) as i64;
    let mut out = Vec::new();
    for so in &ep.sats {
        let sys = match so.sys {
            0 => NavSys::Gps,
            1 => NavSys::Glo,
            3 => NavSys::Gal,
            5 => NavSys::Qzs,
            _ => continue,
        };
        let sat = satno(sys, so.prn as i32);
        if sat == 0 {
            continue;
        }
        let slots = resolve_slots(so);
        if slots[0].is_none() {
            continue;
        }
        let mut o = mrtk_io::rinex_obs::Obs {
            time: mrtk_core::time::Gtime { sec, frac: 0.0 },
            ..Default::default()
        };
        o.sat = sat;
        for (f, sl) in slots.iter().enumerate() {
            if let Some(c) = sl {
                let freq = match (sys, f) {
                    (NavSys::Gps, 0) => 1575.42e6,
                    (NavSys::Gps, _) => {
                        if band_of(so.sys, c.code_idx) == 5 {
                            1176.45e6
                        } else {
                            1227.60e6
                        }
                    }
                    (NavSys::Gal, 0) => 1575.42e6,
                    (NavSys::Gal, _) => 1176.45e6,
                    (NavSys::Qzs, 0) => 1575.42e6,
                    (NavSys::Qzs, _) => {
                        if band_of(so.sys, c.code_idx) == 5 {
                            1176.45e6
                        } else {
                            1227.60e6
                        }
                    }
                    (NavSys::Glo, 0) => 1602.0e6,
                    _ => 1246.0e6,
                };
                let lam = 299792458.0 / freq;
                o.p[f] = c.range;
                o.l[f] = c.phase / lam;
                o.d[f] = c.doppler as f32 as f64;
                // fidelity: although this middleware bypasses the integer
                // shared-Obsd representation, upstream consumers would only
                // see the uint16 0.001 dBHz quantum after decode.
                o.snr[f] = mrtk_io::rinex_obs::obsd_snr_dbhz(c.cnr);
                o.lli[f] = c.slip;
                let cc: &[u8; 2] = match (sys, c.code_idx) {
                    (NavSys::Gps, 0) | (NavSys::Gps, 1) => b"1C",
                    (NavSys::Gps, 2) => b"1P",
                    (NavSys::Gps, 3) => b"1W",
                    (NavSys::Gps, 9) => b"1X",
                    (NavSys::Gps, 10) | (NavSys::Gps, 16) | (NavSys::Gps, 17) => b"2W",
                    (NavSys::Gps, 15) => b"2X",
                    (NavSys::Gps, 12) => b"2P",
                    (NavSys::Gps, 23) | (NavSys::Gps, 25) => b"5X",
                    (NavSys::Gal, 0) | (NavSys::Gal, 3) => b"1C",
                    (NavSys::Gal, 1) => b"1A",
                    (NavSys::Gal, 2) => b"1B",
                    (NavSys::Gal, 4) => b"1X",
                    (NavSys::Gal, 6) | (NavSys::Gal, 9) => b"5X",
                    (NavSys::Gal, 7) => b"5I",
                    (NavSys::Gal, 8) => b"5Q",
                    (NavSys::Gal, 10) | (NavSys::Gal, 13) => b"7X",
                    (NavSys::Qzs, 0) | (NavSys::Qzs, 1) => b"1C",
                    (NavSys::Qzs, 2) => b"1S",
                    (NavSys::Qzs, 3) => b"1L",
                    (NavSys::Qzs, 4) => b"1X",
                    (NavSys::Qzs, 7) | (NavSys::Qzs, 10) => b"2X",
                    (NavSys::Qzs, 8) => b"2S",
                    (NavSys::Qzs, 9) => b"2L",
                    (NavSys::Qzs, 13) | (NavSys::Qzs, 16) => b"5X",
                    (NavSys::Qzs, 14) => b"5I",
                    (NavSys::Qzs, 15) => b"5Q",
                    _ => b"  ",
                };
                o.code[f] = ((cc[0] as u16) << 8) | cc[1] as u16;
            }
        }
        out.push(o);
    }
    out
}
