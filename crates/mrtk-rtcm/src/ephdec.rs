#![allow(clippy::excessive_precision)]
// upstream bit-scale constants are written with full decimal precision
//! fidelity: mrtk_rtcm3.c ephemeris/station lanes — type 1019 GPS LNAV,
//! 1020 GLONASS, 1033 receiver+antenna descriptor; bit-level decode semantics
//! including week adjustment, unchanged-message suppression and staid testing

use crate::frame::getbitu;
use crate::rtcm::Rtcm;
use mrtk_core::time::Gtime;
use mrtk_nav::eph::{Eph, Geph};

pub const SC2RAD: f64 = std::f64::consts::PI;
const P2_5: f64 = 0.03125;
const P2_11: f64 = 4.882812500000000E-04;
const P2_19: f64 = 1.907348632812500E-06;
const P2_20: f64 = 9.536743164062500E-07;
const P2_29: f64 = 1.862645149230957E-09;
const P2_30: f64 = 9.313225746154785E-10;
const P2_31: f64 = 4.656612873077393E-10;
const P2_33: f64 = 1.164153218269348E-10;
const P2_40: f64 = 9.094947017729280E-13;
const P2_43: f64 = 1.136868377216160E-13;
const P2_55: f64 = 2.775557561562891E-17;

/// fidelity: sign-extended two-complement bit read
fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let bits = getbitu(buff, pos, len);
    if len < 32 && (bits >> (len - 1)) & 1 != 0 {
        (bits as i32) - (1i32 << len)
    } else {
        bits as i32
    }
}

pub const SYS_GPS: i32 = 1;
pub const SYS_SBS: i32 = 8;
pub const SYS_GLO: i32 = 2;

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
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    /* upstream timeget returns utc-frame seconds; utc2gpst converts at use */
    Gtime {
        sec: now.as_secs() as i64,
        frac: now.subsec_nanos() as f64 * 1e-9,
    }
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
