// upstream bit-scale constants are written with full decimal precision
//! fidelity: mrtk_rtcm3.c ephemeris/station lanes — type 1019 GPS LNAV,
//! 1020 GLONASS, 1033 receiver+antenna descriptor; bit-level decode semantics
//! including week adjustment, unchanged-message suppression and staid testing

use crate::frame::{getbitu, setbitu};
use crate::msm::setbits;
use crate::rtcm::Rtcm;
use mrtk_core::time::Gtime;
use mrtk_nav::eph::{Eph, Geph};

pub const SC2RAD: f64 = std::f64::consts::PI;
pub(crate) const P2_5: f64 = 0.03125;
const P2_11: f64 = 4.882812500000000E-04;
pub(crate) const P2_19: f64 = 1.907348632812500E-06;
const P2_20: f64 = 9.536743164062500E-07;
const P2_28: f64 = 3.725290298461914E-09;
pub(crate) const P2_29: f64 = 1.862645149230957E-09;
const P2_30: f64 = 9.313225746154785E-10;
pub(crate) const P2_31: f64 = 4.656612873077393E-10;
pub(crate) const P2_33: f64 = 1.164153218269348E-10;
const P2_40: f64 = 9.094947017729280E-13;
const P2_41: f64 = 4.547473508864641E-13;
pub(crate) const P2_43: f64 = 1.136868377216160E-13;
pub(crate) const P2_55: f64 = 2.775557561562891E-17;
const P2_6: f64 = 0.015625;
const P2_32: f64 = 2.328306436538696E-10;
const P2_34: f64 = 5.820766091346740E-11;
const P2_46: f64 = 1.421085471520200E-14;
const P2_50: f64 = 8.881784197001252E-16;
const P2_59: f64 = 1.734723475976810E-18;
const P2_66: f64 = 1.355252715606880E-20;

/// fidelity: sign-extended two-complement bit read
fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let bits = getbitu(buff, pos, len);
    if len < 32 && (bits >> (len - 1)) & 1 != 0 {
        ((bits as i64) - (1i64 << len)) as i32
    } else {
        bits as i32
    }
}

pub const SYS_GPS: i32 = 1;
pub const SYS_SBS: i32 = 2;
pub const SYS_GLO: i32 = 4;
pub const SYS_GAL: i32 = 8;
pub const SYS_QZS: i32 = 16;
pub const SYS_CMP: i32 = 32;
pub const SYS_IRN: i32 = 64;

/// fidelity: getbitg — GLONASS sign-magnitude bits
pub fn getbitg(buff: &[u8], pos: usize, len: usize) -> f64 {
    let value = getbitu(buff, pos + 1, len - 1) as f64;
    if getbitu(buff, pos, 1) != 0 {
        -value
    } else {
        value
    }
}

/// fidelity: timeget — current system time as Gtime (unix seconds + fraction)
pub fn timeget() -> Gtime {
    /* upstream timeget is the process-global replay-adjusted UTC clock */
    mrtk_core::time::timeget()
}

/// fidelity: adjgpsweek — expand the broadcast week against the current time
pub fn adjgpsweek(week: i32, now: Gtime) -> i32 {
    let (w, _) = now.utc2gpst().time2gpst();
    let mut w = w;
    if w < 1560 {
        w = 1560;
    }
    week + (((w as i64) - week as i64 + 1) / 1024 * 1024) as i32
}

/// fidelity: adjbdtweek — expand the broadcast BDT week against current time
pub fn adjbdtweek(week: i32, now: Gtime) -> i32 {
    let (mut w, _) = now.utc2gpst().gpst2bdt().time2bdt();
    if w < 1 {
        w = 1;
    }
    week + (((w as i64) - week as i64 + 512) / 1024 * 1024) as i32
}

/// fidelity: test_staid — first/mismatched station id semantics
pub fn test_staid(rtcm: &mut Rtcm, staid: i32) -> bool {
    if let Some(pos) = rtcm.opt.find("-STA=") {
        if let Ok(id) = rtcm.opt[pos + 5..]
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap_or("")
            .parse::<i32>()
        {
            if staid != id {
                return false;
            }
        }
    }
    if rtcm.staid == 0 || rtcm.obsflag != 0 {
        rtcm.staid = staid;
    } else if staid != rtcm.staid {
        rtcm.staid = 0;
        return false;
    }
    true
}

/// fidelity: decode_type1019 — GPS LNAV ephemeris
pub fn decode_type1019(rtcm: &mut Rtcm) -> i32 {
    let mut eph = Eph::default();
    let mut i = 24 + 12usize;
    if i + 476 <= rtcm.len * 8 {
        let mut prn = getbitu(&rtcm.buff, i, 6) as i32;
        i += 6;
        let week = getbitu(&rtcm.buff, i, 10) as i32;
        i += 10;
        eph.sva = getbitu(&rtcm.buff, i, 4) as i32;
        i += 4;
        eph.code = getbitu(&rtcm.buff, i, 2) as i32;
        i += 2;
        eph.idot = getbits(&rtcm.buff, i, 14) as f64 * P2_43 * SC2RAD;
        i += 14;
        eph.iode = getbitu(&rtcm.buff, i, 8) as i32;
        i += 8;
        let toc = getbitu(&rtcm.buff, i, 16) as f64 * 16.0;
        i += 16;
        eph.f2 = getbits(&rtcm.buff, i, 8) as f64 * P2_55;
        i += 8;
        eph.f1 = getbits(&rtcm.buff, i, 16) as f64 * P2_43;
        i += 16;
        eph.f0 = getbits(&rtcm.buff, i, 22) as f64 * P2_31;
        i += 22;
        eph.iodc = getbitu(&rtcm.buff, i, 10) as i32;
        i += 10;
        eph.crs = getbits(&rtcm.buff, i, 16) as f64 * P2_5;
        i += 16;
        eph.deln = getbits(&rtcm.buff, i, 16) as f64 * P2_43 * SC2RAD;
        i += 16;
        eph.m0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
        i += 32;
        eph.cuc = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
        i += 16;
        eph.e = getbitu(&rtcm.buff, i, 32) as f64 * P2_33;
        i += 32;
        eph.cus = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
        i += 16;
        let sqrt_a = getbitu(&rtcm.buff, i, 32) as f64 * P2_19;
        i += 32;
        eph.toes = getbitu(&rtcm.buff, i, 16) as f64 * 16.0;
        i += 16;
        eph.cic = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
        i += 16;
        eph.omg0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
        i += 32;
        eph.cis = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
        i += 16;
        eph.i0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
        i += 32;
        eph.crc = getbits(&rtcm.buff, i, 16) as f64 * P2_5;
        i += 16;
        eph.omg = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
        i += 32;
        eph.omgd = getbits(&rtcm.buff, i, 24) as f64 * P2_43 * SC2RAD;
        i += 24;
        eph.tgd[0] = getbits(&rtcm.buff, i, 8) as f64 * P2_31;
        i += 8;
        eph.svh = getbitu(&rtcm.buff, i, 6) as i32;
        i += 6;
        eph.flag = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        eph.fit = if getbitu(&rtcm.buff, i, 1) != 0 {
            0.0
        } else {
            4.0
        };
        let sys = if prn >= 40 {
            prn += 80;
            SYS_SBS
        } else {
            SYS_GPS
        };
        let sat = crate::msm::satno_of(sys, prn);
        if sat == 0 {
            return -1;
        }
        eph.sat = sat;
        eph.type_ = 0;
        eph.week = adjgpsweek(week, timeget());
        if rtcm.time.sec == 0 {
            rtcm.time = timeget().utc2gpst();
        }
        let tt = Gtime::gpst(eph.week, eph.toes).timediff(&rtcm.time);
        if tt < -302400.0 {
            eph.week += 1;
        } else if tt >= 302400.0 {
            eph.week -= 1;
        }
        eph.toe = Gtime::gpst(eph.week, eph.toes);
        eph.toc = Gtime::gpst(eph.week, toc);
        eph.ttr = rtcm.time;
        eph.a = sqrt_a * sqrt_a;
        if !rtcm.opt.contains("-EPHALL")
            && (sat as usize) <= rtcm.nav_eph.len()
            && eph.iode == rtcm.nav_eph[(sat - 1) as usize].iode
        {
            return 0; /* unchanged */
        }
        rtcm.nav_eph[(sat - 1) as usize] = eph;
        rtcm.ephsat = sat;
        rtcm.ephset = 0;
        2
    } else {
        -1
    }
}

/// fidelity: decode_type1020 — GLONASS ephemeris
pub fn decode_type1020(rtcm: &mut Rtcm) -> i32 {
    let mut geph = Geph::default();
    let mut i = 24 + 12usize;
    if i + 348 <= rtcm.len * 8 {
        let prn = getbitu(&rtcm.buff, i, 6) as i32;
        i += 6;
        geph.frq = getbitu(&rtcm.buff, i, 5) as i32 - 7;
        i += 5;
        let cn = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        let cn_a = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        let p1 = getbitu(&rtcm.buff, i, 2) as i32;
        i += 2;
        let tk_h = getbitu(&rtcm.buff, i, 5) as f64;
        i += 5;
        let tk_m = getbitu(&rtcm.buff, i, 6) as f64;
        i += 6;
        let tk_s = getbitu(&rtcm.buff, i, 1) as f64 * 30.0;
        i += 1;
        let bn = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        let p2 = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        let tb = getbitu(&rtcm.buff, i, 7) as i32;
        i += 7;
        for k in 0..3 {
            geph.vel[k] = getbitg(&rtcm.buff, i, 24) * P2_20 * 1E3;
            i += 24;
            geph.pos[k] = getbitg(&rtcm.buff, i, 27) * P2_11 * 1E3;
            i += 27;
            geph.acc[k] = getbitg(&rtcm.buff, i, 5) * P2_30 * 1E3;
            i += 5;
        }
        let p3 = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        geph.gamn = getbitg(&rtcm.buff, i, 11) * P2_40;
        i += 11;
        let p = getbitu(&rtcm.buff, i, 2) as i32;
        i += 2;
        let ln = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        geph.taun = getbitg(&rtcm.buff, i, 22) * P2_30;
        i += 22;
        geph.dtaun = getbitg(&rtcm.buff, i, 5) * P2_30;
        i += 5;
        geph.age = getbitu(&rtcm.buff, i, 5) as i32;
        i += 5;
        let p4 = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        geph.sva = getbitu(&rtcm.buff, i, 4) as i32;
        i += 4 + 11;
        let m = getbitu(&rtcm.buff, i, 2) as i32;
        let sat = crate::msm::satno_of(SYS_GLO, prn);
        if sat == 0 {
            return -1;
        }
        geph.sat = sat;
        geph.svh = (ln << 3) + (cn_a << 2) + (cn << 1) + bn;
        geph.flags = (m << 7) + (p4 << 6) + (p3 << 5) + (p2 << 4) + (p1 << 2) + p;
        geph.iode = tb & 0x7F;
        if rtcm.time.sec == 0 {
            rtcm.time = timeget().utc2gpst();
        }
        let (week, tow_full) = rtcm.time.gpst2utc().time2gpst();
        let tod = tow_full % 86400.0;
        let tow = tow_full - tod;
        let mut tof = tk_h * 3600.0 + tk_m * 60.0 + tk_s - 10800.0; /* lt->utc */
        if tof < tod - 43200.0 {
            tof += 86400.0;
        } else if tof > tod + 43200.0 {
            tof -= 86400.0;
        }
        geph.tof = Gtime::gpst(week, tow + tof).utc2gpst();
        let mut toe = tb as f64 * 900.0 - 10800.0; /* lt->utc */
        if toe < tod - 43200.0 {
            toe += 86400.0;
        } else if toe > tod + 43200.0 {
            toe -= 86400.0;
        }
        geph.toe = Gtime::gpst(week, tow + toe).utc2gpst();
        if !rtcm.opt.contains("-EPHALL") {
            let prev = &rtcm.nav_geph[(prn - 1) as usize];
            if geph.toe.timediff(&prev.toe).abs() < 1.0 && geph.svh == prev.svh {
                return 0;
            }
        }
        rtcm.nav_geph[(prn - 1) as usize] = geph;
        rtcm.ephsat = sat;
        rtcm.ephset = 0;
        2
    } else {
        -1
    }
}

fn finish_gpslike_eph(rtcm: &mut Rtcm, mut eph: Eph, week: i32, toc: f64, sqrt_a: f64) -> i32 {
    eph.week = adjgpsweek(week, timeget());
    if rtcm.time.sec == 0 {
        rtcm.time = timeget().utc2gpst();
    }
    let tt = Gtime::gpst(eph.week, eph.toes).timediff(&rtcm.time);
    if tt < -302400.0 {
        eph.week += 1;
    } else if tt >= 302400.0 {
        eph.week -= 1;
    }
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = Gtime::gpst(eph.week, toc);
    eph.ttr = rtcm.time;
    eph.a = sqrt_a * sqrt_a;
    let idx = (eph.sat - 1) as usize;
    if !rtcm.opt.contains("-EPHALL")
        && idx < rtcm.nav_eph.len()
        && eph.iode == rtcm.nav_eph[idx].iode
        && eph.iodc == rtcm.nav_eph[idx].iodc
    {
        return 0;
    }
    rtcm.nav_eph[idx] = eph;
    rtcm.ephsat = eph.sat;
    rtcm.ephset = 0;
    2
}

/// fidelity: decode_type1041 — NavIC/IRNSS LNAV ephemeris
pub fn decode_type1041(rtcm: &mut Rtcm) -> i32 {
    let mut eph = Eph::default();
    let mut i = 24 + 12usize;
    if i + 482 - 12 > rtcm.len * 8 {
        return -1;
    }
    let prn = getbitu(&rtcm.buff, i, 6) as i32;
    i += 6;
    let week = getbitu(&rtcm.buff, i, 10) as i32;
    i += 10;
    eph.f0 = getbits(&rtcm.buff, i, 22) as f64 * P2_31;
    i += 22;
    eph.f1 = getbits(&rtcm.buff, i, 16) as f64 * P2_43;
    i += 16;
    eph.f2 = getbits(&rtcm.buff, i, 8) as f64 * P2_55;
    i += 8;
    eph.sva = getbitu(&rtcm.buff, i, 4) as i32;
    i += 4;
    let toc = getbitu(&rtcm.buff, i, 16) as f64 * 16.0;
    i += 16;
    eph.tgd[0] = getbits(&rtcm.buff, i, 8) as f64 * P2_31;
    i += 8;
    eph.deln = getbits(&rtcm.buff, i, 22) as f64 * P2_41 * SC2RAD;
    i += 22;
    eph.iode = getbitu(&rtcm.buff, i, 8) as i32;
    i += 8 + 10;
    eph.svh = getbitu(&rtcm.buff, i, 2) as i32;
    i += 2;
    eph.cuc = getbits(&rtcm.buff, i, 15) as f64 * P2_28;
    i += 15;
    eph.cus = getbits(&rtcm.buff, i, 15) as f64 * P2_28;
    i += 15;
    eph.cic = getbits(&rtcm.buff, i, 15) as f64 * P2_28;
    i += 15;
    eph.cis = getbits(&rtcm.buff, i, 15) as f64 * P2_28;
    i += 15;
    eph.crc = getbits(&rtcm.buff, i, 15) as f64 * 0.0625;
    i += 15;
    eph.crs = getbits(&rtcm.buff, i, 15) as f64 * 0.0625;
    i += 15;
    eph.idot = getbits(&rtcm.buff, i, 14) as f64 * P2_43 * SC2RAD;
    i += 14;
    eph.m0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.toes = getbitu(&rtcm.buff, i, 16) as f64 * 16.0;
    i += 16;
    eph.e = getbitu(&rtcm.buff, i, 32) as f64 * P2_33;
    i += 32;
    let sqrt_a = getbitu(&rtcm.buff, i, 32) as f64 * P2_19;
    i += 32;
    eph.omg0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omg = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omgd = getbits(&rtcm.buff, i, 22) as f64 * P2_41 * SC2RAD;
    i += 22;
    eph.i0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    let sat = crate::msm::satno_of(SYS_IRN, prn);
    if sat == 0 {
        return -1;
    }
    eph.sat = sat;
    eph.type_ = 0;
    eph.iodc = eph.iode;
    finish_gpslike_eph(rtcm, eph, week, toc, sqrt_a)
}

/// fidelity: decode_type1044 — QZSS ephemeris
pub fn decode_type1044(rtcm: &mut Rtcm) -> i32 {
    let mut eph = Eph::default();
    let mut i = 24 + 12usize;
    if i + 473 > rtcm.len * 8 {
        return -1;
    }
    let prn = getbitu(&rtcm.buff, i, 4) as i32 + 192;
    i += 4;
    let toc = getbitu(&rtcm.buff, i, 16) as f64 * 16.0;
    i += 16;
    eph.f2 = getbits(&rtcm.buff, i, 8) as f64 * P2_55;
    i += 8;
    eph.f1 = getbits(&rtcm.buff, i, 16) as f64 * P2_43;
    i += 16;
    eph.f0 = getbits(&rtcm.buff, i, 22) as f64 * P2_31;
    i += 22;
    eph.iode = getbitu(&rtcm.buff, i, 8) as i32;
    i += 8;
    eph.crs = getbits(&rtcm.buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.deln = getbits(&rtcm.buff, i, 16) as f64 * P2_43 * SC2RAD;
    i += 16;
    eph.m0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cuc = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.e = getbitu(&rtcm.buff, i, 32) as f64 * P2_33;
    i += 32;
    eph.cus = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    let sqrt_a = getbitu(&rtcm.buff, i, 32) as f64 * P2_19;
    i += 32;
    eph.toes = getbitu(&rtcm.buff, i, 16) as f64 * 16.0;
    i += 16;
    eph.cic = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.omg0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cis = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.i0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.crc = getbits(&rtcm.buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.omg = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omgd = getbits(&rtcm.buff, i, 24) as f64 * P2_43 * SC2RAD;
    i += 24;
    eph.idot = getbits(&rtcm.buff, i, 14) as f64 * P2_43 * SC2RAD;
    i += 14;
    eph.code = getbitu(&rtcm.buff, i, 2) as i32;
    i += 2;
    let week = getbitu(&rtcm.buff, i, 10) as i32;
    i += 10;
    eph.sva = getbitu(&rtcm.buff, i, 4) as i32;
    i += 4;
    eph.svh = getbitu(&rtcm.buff, i, 6) as i32;
    i += 6;
    eph.tgd[0] = getbits(&rtcm.buff, i, 8) as f64 * P2_31;
    i += 8;
    eph.iodc = getbitu(&rtcm.buff, i, 10) as i32;
    i += 10;
    eph.fit = if getbitu(&rtcm.buff, i, 1) != 0 {
        0.0
    } else {
        2.0
    };
    let sat = crate::msm::satno_of(SYS_QZS, prn);
    if sat == 0 {
        return -1;
    }
    eph.sat = sat;
    eph.type_ = 0;
    eph.flag = 1;
    finish_gpslike_eph(rtcm, eph, week, toc, sqrt_a)
}

/// fidelity: decode_type1045 — Galileo F/NAV ephemeris
pub fn decode_type1045(rtcm: &mut Rtcm) -> i32 {
    if rtcm.opt.contains("-GALINAV") {
        return 0;
    }
    let mut eph = Eph::default();
    let mut i = 24 + 12usize;
    if i + 484 > rtcm.len * 8 {
        return -1;
    }
    let prn = getbitu(&rtcm.buff, i, 6) as i32;
    i += 6;
    let week = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12;
    eph.iode = getbitu(&rtcm.buff, i, 10) as i32;
    i += 10;
    eph.sva = getbitu(&rtcm.buff, i, 8) as i32;
    i += 8;
    eph.idot = getbits(&rtcm.buff, i, 14) as f64 * P2_43 * SC2RAD;
    i += 14;
    let toc = getbitu(&rtcm.buff, i, 14) as f64 * 60.0;
    i += 14;
    eph.f2 = getbits(&rtcm.buff, i, 6) as f64 * P2_59;
    i += 6;
    eph.f1 = getbits(&rtcm.buff, i, 21) as f64 * P2_46;
    i += 21;
    eph.f0 = getbits(&rtcm.buff, i, 31) as f64 * P2_34;
    i += 31;
    eph.crs = getbits(&rtcm.buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.deln = getbits(&rtcm.buff, i, 16) as f64 * P2_43 * SC2RAD;
    i += 16;
    eph.m0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cuc = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.e = getbitu(&rtcm.buff, i, 32) as f64 * P2_33;
    i += 32;
    eph.cus = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    let sqrt_a = getbitu(&rtcm.buff, i, 32) as f64 * P2_19;
    i += 32;
    eph.toes = getbitu(&rtcm.buff, i, 14) as f64 * 60.0;
    i += 14;
    eph.cic = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.omg0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cis = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.i0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.crc = getbits(&rtcm.buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.omg = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omgd = getbits(&rtcm.buff, i, 24) as f64 * P2_43 * SC2RAD;
    i += 24;
    eph.tgd[0] = getbits(&rtcm.buff, i, 10) as f64 * P2_32;
    i += 10;
    let e5a_hs = getbitu(&rtcm.buff, i, 2) as i32;
    i += 2;
    let e5a_dvs = getbitu(&rtcm.buff, i, 1) as i32;
    i += 1;
    let _rsv = getbitu(&rtcm.buff, i, 7);
    let sat = crate::msm::satno_of(SYS_GAL, prn);
    if sat == 0 {
        return -1;
    }
    eph.sat = sat;
    eph.type_ = 1;
    eph.week = week + 1024;
    if rtcm.time.sec == 0 {
        rtcm.time = timeget().utc2gpst();
    }
    let tt = Gtime::gpst(eph.week, eph.toes).timediff(&rtcm.time);
    if tt < -302400.0 {
        eph.week += 1;
    } else if tt >= 302400.0 {
        eph.week -= 1;
    }
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = Gtime::gpst(eph.week, toc);
    eph.ttr = rtcm.time;
    eph.a = sqrt_a * sqrt_a;
    eph.svh = (e5a_hs << 4) + (e5a_dvs << 3);
    eph.code = (1 << 1) + (1 << 8);
    eph.iodc = eph.iode;
    let idx = (sat - 1) as usize + crate::msm::MAXSAT;
    if !rtcm.opt.contains("-EPHALL")
        && idx < rtcm.nav_eph.len()
        && eph.iode == rtcm.nav_eph[idx].iode
    {
        return 0;
    }
    rtcm.nav_eph[idx] = eph;
    rtcm.ephsat = sat;
    rtcm.ephset = 1;
    2
}

/// fidelity: decode_type1046 — Galileo I/NAV ephemeris
pub fn decode_type1046(rtcm: &mut Rtcm) -> i32 {
    if rtcm.opt.contains("-GALFNAV") {
        return 0;
    }
    let mut eph = Eph::default();
    let mut i = 24 + 12usize;
    if i + 492 > rtcm.len * 8 {
        return -1;
    }
    let prn = getbitu(&rtcm.buff, i, 6) as i32;
    i += 6;
    let week = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12;
    eph.iode = getbitu(&rtcm.buff, i, 10) as i32;
    i += 10;
    eph.sva = getbitu(&rtcm.buff, i, 8) as i32;
    i += 8;
    eph.idot = getbits(&rtcm.buff, i, 14) as f64 * P2_43 * SC2RAD;
    i += 14;
    let toc = getbitu(&rtcm.buff, i, 14) as f64 * 60.0;
    i += 14;
    eph.f2 = getbits(&rtcm.buff, i, 6) as f64 * P2_59;
    i += 6;
    eph.f1 = getbits(&rtcm.buff, i, 21) as f64 * P2_46;
    i += 21;
    eph.f0 = getbits(&rtcm.buff, i, 31) as f64 * P2_34;
    i += 31;
    eph.crs = getbits(&rtcm.buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.deln = getbits(&rtcm.buff, i, 16) as f64 * P2_43 * SC2RAD;
    i += 16;
    eph.m0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cuc = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.e = getbitu(&rtcm.buff, i, 32) as f64 * P2_33;
    i += 32;
    eph.cus = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    let sqrt_a = getbitu(&rtcm.buff, i, 32) as f64 * P2_19;
    i += 32;
    eph.toes = getbitu(&rtcm.buff, i, 14) as f64 * 60.0;
    i += 14;
    eph.cic = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.omg0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cis = getbits(&rtcm.buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.i0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.crc = getbits(&rtcm.buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.omg = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omgd = getbits(&rtcm.buff, i, 24) as f64 * P2_43 * SC2RAD;
    i += 24;
    eph.tgd[0] = getbits(&rtcm.buff, i, 10) as f64 * P2_32;
    i += 10;
    eph.tgd[1] = getbits(&rtcm.buff, i, 10) as f64 * P2_32;
    i += 10;
    let e5b_hs = getbitu(&rtcm.buff, i, 2) as i32;
    i += 2;
    let e5b_dvs = getbitu(&rtcm.buff, i, 1) as i32;
    i += 1;
    let e1_hs = getbitu(&rtcm.buff, i, 2) as i32;
    i += 2;
    let e1_dvs = getbitu(&rtcm.buff, i, 1) as i32;
    let sat = crate::msm::satno_of(SYS_GAL, prn);
    if sat == 0 {
        return -1;
    }
    eph.sat = sat;
    eph.type_ = 0;
    eph.week = week + 1024;
    if rtcm.time.sec == 0 {
        rtcm.time = timeget().utc2gpst();
    }
    let tt = Gtime::gpst(eph.week, eph.toes).timediff(&rtcm.time);
    if tt < -302400.0 {
        eph.week += 1;
    } else if tt >= 302400.0 {
        eph.week -= 1;
    }
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = Gtime::gpst(eph.week, toc);
    eph.ttr = rtcm.time;
    eph.a = sqrt_a * sqrt_a;
    eph.svh = (e5b_hs << 7) + (e5b_dvs << 6) + (e1_hs << 1) + e1_dvs;
    eph.code = (1 << 0) + (1 << 2) + (1 << 9);
    eph.iodc = eph.iode;
    let idx = (sat - 1) as usize;
    if !rtcm.opt.contains("-EPHALL")
        && idx < rtcm.nav_eph.len()
        && eph.iode == rtcm.nav_eph[idx].iode
    {
        return 0;
    }
    rtcm.nav_eph[idx] = eph;
    rtcm.ephsat = sat;
    rtcm.ephset = 0;
    2
}

/// fidelity: decode_type1042/63 — BeiDou ephemeris
pub fn decode_type1042(rtcm: &mut Rtcm) -> i32 {
    let mut eph = Eph::default();
    let mut i = 24 + 12usize;
    if i + 499 > rtcm.len * 8 {
        return -1;
    }
    let prn = getbitu(&rtcm.buff, i, 6) as i32;
    i += 6;
    let week = getbitu(&rtcm.buff, i, 13) as i32;
    i += 13;
    eph.sva = getbitu(&rtcm.buff, i, 4) as i32;
    i += 4;
    eph.idot = getbits(&rtcm.buff, i, 14) as f64 * P2_43 * SC2RAD;
    i += 14;
    eph.iode = getbitu(&rtcm.buff, i, 5) as i32;
    i += 5;
    let toc = getbitu(&rtcm.buff, i, 17) as f64 * 8.0;
    i += 17;
    eph.f2 = getbits(&rtcm.buff, i, 11) as f64 * P2_66;
    i += 11;
    eph.f1 = getbits(&rtcm.buff, i, 22) as f64 * P2_50;
    i += 22;
    eph.f0 = getbits(&rtcm.buff, i, 24) as f64 * P2_33;
    i += 24;
    eph.iodc = getbitu(&rtcm.buff, i, 5) as i32;
    i += 5;
    eph.crs = getbits(&rtcm.buff, i, 18) as f64 * P2_6;
    i += 18;
    eph.deln = getbits(&rtcm.buff, i, 16) as f64 * P2_43 * SC2RAD;
    i += 16;
    eph.m0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cuc = getbits(&rtcm.buff, i, 18) as f64 * P2_31;
    i += 18;
    eph.e = getbitu(&rtcm.buff, i, 32) as f64 * P2_33;
    i += 32;
    eph.cus = getbits(&rtcm.buff, i, 18) as f64 * P2_31;
    i += 18;
    let sqrt_a = getbitu(&rtcm.buff, i, 32) as f64 * P2_19;
    i += 32;
    eph.toes = getbitu(&rtcm.buff, i, 17) as f64 * 8.0;
    i += 17;
    eph.cic = getbits(&rtcm.buff, i, 18) as f64 * P2_31;
    i += 18;
    eph.omg0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cis = getbits(&rtcm.buff, i, 18) as f64 * P2_31;
    i += 18;
    eph.i0 = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.crc = getbits(&rtcm.buff, i, 18) as f64 * P2_6;
    i += 18;
    eph.omg = getbits(&rtcm.buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omgd = getbits(&rtcm.buff, i, 24) as f64 * P2_43 * SC2RAD;
    i += 24;
    eph.tgd[0] = getbits(&rtcm.buff, i, 10) as f64 * 1E-10;
    i += 10;
    eph.tgd[1] = getbits(&rtcm.buff, i, 10) as f64 * 1E-10;
    i += 10;
    eph.svh = getbitu(&rtcm.buff, i, 1) as i32;
    let sat = crate::msm::satno_of(SYS_CMP, prn);
    if sat == 0 {
        return -1;
    }
    eph.sat = sat;
    eph.type_ = if (6..=58).contains(&prn) { 0 } else { 1 };
    eph.week = adjbdtweek(week, timeget());
    if rtcm.time.sec == 0 {
        rtcm.time = timeget().utc2gpst();
    }
    let tt = Gtime::bdt(eph.week, eph.toes)
        .bdt2gpst()
        .timediff(&rtcm.time);
    if tt < -302400.0 {
        eph.week += 1;
    } else if tt >= 302400.0 {
        eph.week -= 1;
    }
    eph.toe = Gtime::bdt(eph.week, eph.toes).bdt2gpst();
    eph.toc = Gtime::bdt(eph.week, toc).bdt2gpst();
    eph.ttr = rtcm.time;
    eph.a = sqrt_a * sqrt_a;
    let idx = (sat - 1) as usize;
    if !rtcm.opt.contains("-EPHALL")
        && idx < rtcm.nav_eph.len()
        && eph.toe.timediff(&rtcm.nav_eph[idx].toe) == 0.0
        && eph.iode == rtcm.nav_eph[idx].iode
        && eph.iodc == rtcm.nav_eph[idx].iodc
    {
        return 0;
    }
    rtcm.nav_eph[idx] = eph;
    rtcm.ephset = 0;
    rtcm.ephsat = sat;
    2
}

fn getbits_38(buff: &[u8], pos: usize) -> f64 {
    getbits(buff, pos, 32) as f64 * 64.0 + getbitu(buff, pos + 32, 6) as f64
}

fn read_cstr_bits(buff: &[u8], i: &mut usize, len: usize) -> String {
    let mut bytes = Vec::new();
    for _ in 0..len.min(31) {
        let ch = getbitu(buff, *i, 8) as u8;
        bytes.push(ch);
        *i += 8;
    }
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// fidelity: decode_type1230 — GLONASS L1/L2 code-phase biases
pub fn decode_type1230(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24 + 12;
    if i + 20 >= rtcm.len * 8 {
        return -1;
    }
    let staid = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12;
    let align = getbitu(&rtcm.buff, i, 1) as i32;
    i += 1 + 3;
    let mask = getbitu(&rtcm.buff, i, 4) as i32;
    i += 4;
    if !test_staid(rtcm, staid) {
        return -1;
    }
    rtcm.sta_glo_cp_align = align;
    rtcm.sta_glo_cp_bias = [0.0; 4];
    for j in 0..4 {
        if i + 16 > rtcm.len * 8 {
            break;
        }
        if mask & (1 << (3 - j)) == 0 {
            continue;
        }
        let bias = getbits(&rtcm.buff, i, 16);
        i += 16;
        if bias != -32768 {
            rtcm.sta_glo_cp_bias[j] = bias as f64 * 0.02;
        }
    }
    5
}

fn set38bits(buff: &mut [u8], pos: usize, value: f64) {
    let word_h = (value / 64.0).floor() as i64;
    let word_l = (value - word_h as f64 * 64.0) as u64;
    setbits(buff, pos, 32, word_h);
    setbitu(buff, pos + 32, 6, word_l);
}

/// fidelity: encode_type1005 — stationary RTK reference station ARP. QZSS
/// sets the GPS indicator exactly as upstream satsys(SYS_QZS) handling does.
pub fn encode_type1005(rtcm: &mut Rtcm) -> i32 {
    let p = rtcm.sta_pos;
    let mut i = 24usize;
    let mut has_gps = 0u64;
    let mut has_glo = 0u64;
    let mut has_gal = 0u64;
    for row in rtcm.obs.data.iter().take(rtcm.obs.n) {
        let (sys, _) = mrtk_nav::satpos::satsys(row.sat);
        match sys {
            mrtk_nav::satpos::NavSys::Gps | mrtk_nav::satpos::NavSys::Qzs => has_gps = 1,
            mrtk_nav::satpos::NavSys::Glo => has_glo = 1,
            mrtk_nav::satpos::NavSys::Gal => has_gal = 1,
            _ => {}
        }
    }
    if has_gps == 0 && has_glo == 0 && has_gal == 0 {
        has_gps = 1;
    }
    setbitu(&mut rtcm.buff, i, 12, 1005);
    i += 12;
    setbitu(&mut rtcm.buff, i, 12, rtcm.staid as u64);
    i += 12;
    setbitu(&mut rtcm.buff, i, 6, rtcm.sta_itrf as u64);
    i += 6;
    setbitu(&mut rtcm.buff, i, 1, has_gps);
    i += 1;
    setbitu(&mut rtcm.buff, i, 1, has_glo);
    i += 1;
    setbitu(&mut rtcm.buff, i, 1, has_gal);
    i += 1;
    setbitu(&mut rtcm.buff, i, 1, 1);
    i += 1;
    set38bits(&mut rtcm.buff, i, p[0] / 0.0001);
    i += 38;
    setbitu(&mut rtcm.buff, i, 1, 1);
    i += 1;
    setbitu(&mut rtcm.buff, i, 1, 0);
    i += 1;
    set38bits(&mut rtcm.buff, i, p[1] / 0.0001);
    i += 38;
    setbitu(&mut rtcm.buff, i, 2, 0);
    i += 2;
    set38bits(&mut rtcm.buff, i, p[2] / 0.0001);
    rtcm.nbit = i + 38;
    1
}

/// fidelity: decode_type1005 — stationary RTK reference station ARP
pub fn decode_type1005(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24 + 12usize;
    if i + 140 != rtcm.len * 8 {
        return -1;
    }
    let staid = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12;
    let itrf = getbitu(&rtcm.buff, i, 6) as i32;
    i += 6 + 4;
    let rr0 = getbits_38(&rtcm.buff, i);
    i += 38 + 2;
    let rr1 = getbits_38(&rtcm.buff, i);
    i += 38 + 2;
    let rr2 = getbits_38(&rtcm.buff, i);
    if !test_staid(rtcm, staid) {
        return -1;
    }
    rtcm.sta_name = format!("{staid:04}");
    rtcm.sta_deltype = 0;
    rtcm.sta_pos = [rr0 * 0.0001, rr1 * 0.0001, rr2 * 0.0001];
    rtcm.sta_del = [0.0; 3];
    rtcm.sta_hgt = 0.0;
    rtcm.sta_itrf = itrf;
    5
}

/// fidelity: decode_type1006 — stationary RTK reference station ARP with height
pub fn decode_type1006(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24 + 12usize;
    if i + 156 > rtcm.len * 8 {
        return -1;
    }
    let staid = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12;
    let itrf = getbitu(&rtcm.buff, i, 6) as i32;
    i += 6 + 4;
    let rr0 = getbits_38(&rtcm.buff, i);
    i += 38 + 2;
    let rr1 = getbits_38(&rtcm.buff, i);
    i += 38 + 2;
    let rr2 = getbits_38(&rtcm.buff, i);
    i += 38;
    let anth = getbitu(&rtcm.buff, i, 16) as f64;
    if !test_staid(rtcm, staid) {
        return -1;
    }
    rtcm.sta_name = format!("{staid:04}");
    rtcm.sta_deltype = 1;
    rtcm.sta_pos = [rr0 * 0.0001, rr1 * 0.0001, rr2 * 0.0001];
    rtcm.sta_del = [0.0; 3];
    rtcm.sta_hgt = anth * 0.0001;
    rtcm.sta_itrf = itrf;
    5
}

/// fidelity: decode_type1007 — antenna descriptor
pub fn decode_type1007(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24 + 12usize;
    let n = getbitu(&rtcm.buff, i + 12, 8) as usize;
    if i + 28 + 8 * n > rtcm.len * 8 {
        return -1;
    }
    let staid = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12 + 8;
    let des = read_cstr_bits(&rtcm.buff, &mut i, n);
    let setup = getbitu(&rtcm.buff, i, 8) as i32;
    if !test_staid(rtcm, staid) {
        return -1;
    }
    rtcm.sta_name = format!("{staid:04}");
    rtcm.sta_antdes = des;
    rtcm.sta_antsetup = setup;
    rtcm.sta_antsno.clear();
    5
}

/// fidelity: decode_type1008 — antenna descriptor and serial number
pub fn decode_type1008(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24 + 12usize;
    let n = getbitu(&rtcm.buff, i + 12, 8) as usize;
    let m = getbitu(&rtcm.buff, i + 28 + 8 * n, 8) as usize;
    if i + 36 + 8 * (n + m) > rtcm.len * 8 {
        return -1;
    }
    let staid = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12 + 8;
    let des = read_cstr_bits(&rtcm.buff, &mut i, n);
    let setup = getbitu(&rtcm.buff, i, 8) as i32;
    i += 8 + 8;
    let sno = read_cstr_bits(&rtcm.buff, &mut i, m);
    if !test_staid(rtcm, staid) {
        return -1;
    }
    rtcm.sta_name = format!("{staid:04}");
    rtcm.sta_antdes = des;
    rtcm.sta_antsetup = setup;
    rtcm.sta_antsno = sno;
    5
}

/// fidelity: decode_type1033 — receiver + antenna descriptor
pub fn decode_type1033(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24 + 12usize;
    let n = getbitu(&rtcm.buff, i + 12, 8) as usize;
    let m = getbitu(&rtcm.buff, i + 28 + 8 * n, 8) as usize;
    let n1 = getbitu(&rtcm.buff, i + 36 + 8 * (n + m), 8) as usize;
    let n2 = getbitu(&rtcm.buff, i + 44 + 8 * (n + m + n1), 8) as usize;
    let n3 = getbitu(&rtcm.buff, i + 52 + 8 * (n + m + n1 + n2), 8) as usize;
    if i + 60 + 8 * (n + m + n1 + n2 + n3) > rtcm.len * 8 {
        return -1;
    }
    let staid = getbitu(&rtcm.buff, i, 12) as i32;
    i += 12 + 8;
    let readstr = |len: usize, rtcm: &Rtcm, i: &mut usize| -> String {
        let mut s = String::new();
        for _ in 0..len.min(31) {
            let ch = getbitu(&rtcm.buff, *i, 8) as u8;
            if ch != 0 {
                s.push(ch as char);
            }
            *i += 8;
        }
        s
    };
    let des = readstr(n, rtcm, &mut i);
    let _setup = getbitu(&rtcm.buff, i, 8) as i32;
    i += 8 + 8;
    let sno = readstr(m, rtcm, &mut i);
    i += 8;
    let rec = readstr(n1, rtcm, &mut i);
    i += 8;
    let ver = readstr(n2, rtcm, &mut i);
    i += 8;
    let rsn = readstr(n3, rtcm, &mut i);
    if !test_staid(rtcm, staid) {
        return -1;
    }
    rtcm.sta_name = format!("{staid:04}");
    rtcm.sta_antdes = des;
    rtcm.sta_antsetup = _setup;
    rtcm.sta_antsno = sno;
    rtcm.sta_rectype = rec;
    rtcm.sta_recver = ver;
    rtcm.sta_recsno = rsn;
    5
}

#[cfg(test)]
mod tests {
    use super::{P2_34, P2_59, P2_66};

    #[test]
    fn ephemeris_scale_literals_match_upstream_truncated_decimals() {
        /* fidelity: upstream writes these scale factors as truncated decimal
        literals, not exact powers of two. Adjacent decimal roundings change
        decoded Galileo clock coefficients by one f64 ulp, which is visible in
        realtime PPP seed covariance propagation. */
        assert_eq!(-6_203_590.0 * P2_34, -3.61096463166177219e-4);
        assert_eq!(P2_34, 5.820766091346740E-11);
        assert_eq!(P2_59, 1.734723475976810E-18);
        assert_eq!(P2_66, 1.355252715606880E-20);
    }
}

/// fidelity: encode_type1230 — GLONASS L1/L2 code-phase biases
pub fn encode_type1230(rtcm: &mut Rtcm) -> i32 {
    let mut i = 24usize;
    let mut bias = [0i32; 4];
    for (j, out) in bias.iter_mut().enumerate() {
        let mut v = (rtcm.sta_glo_cp_bias[j] / 0.02).round() as i32;
        if v <= -32768 || v > 32767 {
            v = -32768;
        }
        *out = v;
    }
    setbitu(&mut rtcm.buff, i, 12, 1230);
    i += 12;
    setbitu(&mut rtcm.buff, i, 12, rtcm.staid as u64);
    i += 12;
    setbitu(&mut rtcm.buff, i, 1, rtcm.sta_glo_cp_align as u64);
    i += 1;
    setbitu(&mut rtcm.buff, i, 3, 0);
    i += 3;
    setbitu(&mut rtcm.buff, i, 4, 15);
    i += 4;
    for v in bias {
        let bits = (v as i64) & 0xFFFF;
        setbitu(&mut rtcm.buff, i, 16, bits as u64);
        i += 16;
    }
    rtcm.nbit = i;
    1
}
