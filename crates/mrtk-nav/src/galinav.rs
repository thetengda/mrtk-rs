//! fidelity: mrtk_rcvraw.c decode_gal_inav/decode_gal_fnav — Galileo I/NAV and
//! F/NAV navigation data assembly from raw pages (ref [5] 4.3). Used by the
//! SBF GALRAWINAV(4023)/GALRAWFNAV(4022) and u-blox raw-page lanes.

use crate::eph::Eph;
use mrtk_core::time::Gtime;

#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;
#[allow(clippy::excessive_precision)]
const P2_5: f64 = 0.03125;
#[allow(clippy::excessive_precision)]
const P2_8: f64 = 0.00390625;
#[allow(clippy::excessive_precision)]
const P2_15: f64 = 3.0517578125E-05;
#[allow(clippy::excessive_precision)]
const P2_19: f64 = 1.907348632812500E-06;
#[allow(clippy::excessive_precision)]
const P2_29: f64 = 1.862645149230957E-09;
#[allow(clippy::excessive_precision)]
const P2_30: f64 = 9.313225746154785E-10;
#[allow(clippy::excessive_precision)]
const P2_31: f64 = 4.656612873077393E-10;
#[allow(clippy::excessive_precision)]
const P2_32: f64 = 2.328306436538696E-10;
#[allow(clippy::excessive_precision)]
const P2_33: f64 = 1.164153218269348E-10;
#[allow(clippy::excessive_precision)]
const P2_34: f64 = 5.820766091346740E-11;
#[allow(clippy::excessive_precision)]
const P2_43: f64 = 1.136868377216160E-13;
#[allow(clippy::excessive_precision)]
const P2_46: f64 = 1.421085471520200E-14;
#[allow(clippy::excessive_precision)]
const P2_50: f64 = 8.881784197001252E-16;
#[allow(clippy::excessive_precision)]
const P2_59: f64 = 1.734723475976810E-18;

fn getbitu(buff: &[u8], pos: usize, len: usize) -> u32 {
    let mut bits = 0u32;
    for i in pos..pos + len {
        let b = if i / 8 < buff.len() {
            (buff[i / 8] >> (7 - i % 8)) & 1
        } else {
            0
        };
        bits = (bits << 1) | (b as u32);
    }
    bits
}
fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let bits = getbitu(buff, pos, len);
    if len < 32 && (bits >> (len - 1)) & 1 != 0 {
        (bits | (!0u32 << len)) as i32
    } else {
        bits as i32
    }
}

/// fidelity: gst2time — upstream zero point is the GST epoch (1999-08-22,
/// GPST week 1024), so the broadcast GST-week maps to GPST week + 1024
fn gst2time(week: i32, tow: f64) -> Gtime {
    Gtime::gpst(week + 1024, tow)
}

/// fidelity: decode_gal_inav_eph — word types 1-5 of the I/NAV subframe
/// (128 bits per word type, buff[0..112])
fn decode_gal_inav_eph(buff: &[u8]) -> Option<Eph> {
    let mut eph = Eph::default();

    let mut i = 128usize; /* word type 1 */
    let type0 = getbitu(buff, i, 6) as i32;
    i += 6;
    let iod0 = getbitu(buff, i, 10) as i32;
    i += 10;
    eph.toes = getbitu(buff, i, 14) as f64 * 60.0;
    i += 14;
    eph.m0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.e = getbitu(buff, i, 32) as f64 * P2_33;
    i += 32;
    let sqrt_a = getbitu(buff, i, 32) as f64 * P2_19;

    let mut i = 128 * 2; /* word type 2 */
    let type1 = getbitu(buff, i, 6) as i32;
    i += 6;
    let iod1 = getbitu(buff, i, 10) as i32;
    i += 10;
    eph.omg0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.i0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omg = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.idot = getbits(buff, i, 14) as f64 * P2_43 * SC2RAD;

    let mut i = 128 * 3; /* word type 3 */
    let type2 = getbitu(buff, i, 6) as i32;
    i += 6;
    let iod2 = getbitu(buff, i, 10) as i32;
    i += 10;
    eph.omgd = getbits(buff, i, 24) as f64 * P2_43 * SC2RAD;
    i += 24;
    eph.deln = getbits(buff, i, 16) as f64 * P2_43 * SC2RAD;
    i += 16;
    eph.cuc = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.cus = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.crc = getbits(buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.crs = getbits(buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.sva = getbitu(buff, i, 8) as i32;

    let mut i = 128 * 4; /* word type 4 */
    let type3 = getbitu(buff, i, 6) as i32;
    i += 6;
    let iod3 = getbitu(buff, i, 10) as i32;
    i += 10;
    let svid = getbitu(buff, i, 6) as i32;
    i += 6;
    eph.cic = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.cis = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    let toc = getbitu(buff, i, 14) as f64 * 60.0;
    i += 14;
    eph.f0 = getbits(buff, i, 31) as f64 * P2_34;
    i += 31;
    eph.f1 = getbits(buff, i, 21) as f64 * P2_46;
    i += 21;
    eph.f2 = getbits(buff, i, 6) as f64 * P2_59;

    let mut i = 128 * 5; /* word type 5 */
    let type4 = getbitu(buff, i, 6) as i32;
    i += 6 + 11 + 11 + 14 + 5;
    eph.tgd[0] = getbits(buff, i, 10) as f64 * P2_32;
    i += 10; /* BGD E5a/E1 */
    eph.tgd[1] = getbits(buff, i, 10) as f64 * P2_32;
    i += 10; /* BGD E5b/E1 */
    let e5b_hs = getbitu(buff, i, 2) as i32;
    i += 2;
    let e1b_hs = getbitu(buff, i, 2) as i32;
    i += 2;
    let e5b_dvs = getbitu(buff, i, 1) as i32;
    i += 1;
    let e1b_dvs = getbitu(buff, i, 1) as i32;
    i += 1;
    let mut week = getbitu(buff, i, 12) as i32;
    i += 12; /* gst-week */
    let tow = getbitu(buff, i, 20) as f64;

    /* test word types */
    if type0 != 1 || type1 != 2 || type2 != 3 || type3 != 4 || type4 != 5 {
        return None;
    }
    /* test consistency of iod_nav */
    if iod0 != iod1 || iod0 != iod2 || iod0 != iod3 {
        return None;
    }
    if !(1..=36).contains(&svid) {
        return None;
    }
    eph.sat = 59 + svid; /* fidelity: satno(SYS_GAL) — GAL band 60-95 = 59+prn */
    eph.a = sqrt_a * sqrt_a;
    eph.iode = iod0;
    eph.iodc = iod0;
    eph.svh = (e5b_hs << 7) | (e5b_dvs << 6) | (e1b_hs << 1) | e1b_dvs;
    eph.ttr = gst2time(week, tow);
    let tt = gst2time(week, eph.toes).timediff(&eph.ttr);
    if tt > 302400.0 {
        week -= 1; /* week consistent with toe */
    } else if tt < -302400.0 {
        week += 1;
    }
    eph.toe = gst2time(week, eph.toes);
    eph.toc = gst2time(week, toc);
    eph.week = week + 1024; /* gal-week = gst-week + 1024 */
    eph.code = 1 << 9; /* I/NAV: af0-2,Toc,SISA for E5b-E1 */
    eph.type_ = 0; /* ephemeris type = I/NAV */
    Some(eph)
}

/// fidelity: decode_gal_inav_ion — word type 5 iono parameters
fn decode_gal_inav_ion(buff: &[u8]) -> Option<[f64; 4]> {
    let mut i = 128 * 5;
    if getbitu(buff, i, 6) != 5 {
        return None;
    }
    i += 6;
    let mut ion = [0.0; 4];
    ion[0] = getbitu(buff, i, 11) as f64 * 0.25;
    i += 11;
    ion[1] = getbits(buff, i, 11) as f64 * P2_8;
    i += 11;
    ion[2] = getbits(buff, i, 14) as f64 * P2_15;
    i += 14;
    ion[3] = getbitu(buff, i, 5) as f64;
    Some(ion)
}

/// fidelity: decode_gal_inav_utc — word type 6 UTC parameters
fn decode_gal_inav_utc(buff: &[u8]) -> Option<[f64; 8]> {
    let mut i = 128 * 6;
    if getbitu(buff, i, 6) != 6 {
        return None;
    }
    i += 6;
    let mut utc = [0.0; 8];
    utc[0] = getbits(buff, i, 32) as f64 * P2_30;
    i += 32; /* A0 */
    utc[1] = getbits(buff, i, 24) as f64 * P2_50;
    i += 24; /* A1 */
    utc[4] = getbits(buff, i, 8) as f64;
    i += 8; /* dt_LS */
    utc[2] = getbitu(buff, i, 8) as f64 * 3600.0;
    i += 8; /* tot */
    utc[3] = getbitu(buff, i, 8) as f64;
    i += 8; /* WNt */
    utc[5] = getbitu(buff, i, 8) as f64;
    i += 8; /* WN_LSF */
    utc[6] = getbitu(buff, i, 3) as f64;
    i += 3; /* DN */
    utc[7] = getbits(buff, i, 8) as f64; /* dt_LSF */
    Some(utc)
}

/// fidelity: decode_gal_inav — buff[0-15] word type 0 .. buff[96-111] word
/// type 6. Returns (eph, ion, utc) or None on any decode error.
pub fn decode_gal_inav(buff: &[u8]) -> Option<(Eph, [f64; 4], [f64; 8])> {
    let eph = decode_gal_inav_eph(buff)?;
    let ion = decode_gal_inav_ion(buff)?;
    let utc = decode_gal_inav_utc(buff)?;
    Some((eph, ion, utc))
}

/// fidelity: decode_gal_fnav_eph — page types 1-4 of the F/NAV subframe
/// (31 bytes per page, buff[0..124])
fn decode_gal_fnav_eph(buff: &[u8]) -> Option<Eph> {
    let mut eph = Eph::default();

    let mut i = 0usize; /* page type 1 */
    let type0 = getbitu(buff, i, 6) as i32;
    i += 6;
    let svid = getbitu(buff, i, 6) as i32;
    i += 6;
    let iod0 = getbitu(buff, i, 10) as i32;
    i += 10;
    let toc = getbitu(buff, i, 14) as f64 * 60.0;
    i += 14;
    eph.f0 = getbits(buff, i, 31) as f64 * P2_34;
    i += 31;
    eph.f1 = getbits(buff, i, 21) as f64 * P2_46;
    i += 21;
    eph.f2 = getbits(buff, i, 6) as f64 * P2_59;
    i += 6;
    eph.sva = getbitu(buff, i, 8) as i32;
    i += 8 + 11 + 11 + 14 + 5;
    eph.tgd[0] = getbits(buff, i, 10) as f64 * P2_32;
    i += 10; /* BGD E5a/E1 */
    let e5a_hs = getbitu(buff, i, 2) as i32;
    i += 2;
    let mut week0 = getbitu(buff, i, 12) as i32;
    i += 12; /* gst-week */
    let tow0 = getbitu(buff, i, 20) as f64;
    i += 20;
    let e5a_dvs = getbitu(buff, i, 1) as i32;

    let mut i = 31 * 8; /* page type 2 */
    let type1 = getbitu(buff, i, 6) as i32;
    i += 6;
    let iod1 = getbitu(buff, i, 10) as i32;
    i += 10;
    eph.m0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omgd = getbits(buff, i, 24) as f64 * P2_43 * SC2RAD;
    i += 24;
    eph.e = getbitu(buff, i, 32) as f64 * P2_33;
    i += 32;
    let sqrt_a = getbitu(buff, i, 32) as f64 * P2_19;
    i += 32;
    eph.omg0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.idot = getbits(buff, i, 14) as f64 * P2_43 * SC2RAD;
    i += 14;
    let _week1 = getbitu(buff, i, 12) as i32;
    i += 12;
    let _tow1 = getbitu(buff, i, 20) as f64;

    let mut i = 62 * 8; /* page type 3 */
    let type2 = getbitu(buff, i, 6) as i32;
    i += 6;
    let iod2 = getbitu(buff, i, 10) as i32;
    i += 10;
    eph.i0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omg = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.deln = getbits(buff, i, 16) as f64 * P2_43 * SC2RAD;
    i += 16;
    eph.cuc = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.cus = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.crc = getbits(buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.crs = getbits(buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.toes = getbitu(buff, i, 14) as f64 * 60.0;
    i += 14;
    let _week2 = getbitu(buff, i, 12) as i32;
    i += 12;
    let _tow2 = getbitu(buff, i, 20) as f64;

    let mut i = 93 * 8; /* page type 4 */
    let type3 = getbitu(buff, i, 6) as i32;
    i += 6;
    let iod3 = getbitu(buff, i, 10) as i32;
    i += 10;
    eph.cic = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.cis = getbits(buff, i, 16) as f64 * P2_29;

    /* test page types */
    if type0 != 1 || type1 != 2 || type2 != 3 || type3 != 4 {
        return None;
    }
    /* test consistency of iod_nav */
    if iod0 != iod1 || iod0 != iod2 || iod0 != iod3 {
        return None;
    }
    if !(1..=36).contains(&svid) {
        return None;
    }
    eph.sat = 59 + svid; /* fidelity: satno(SYS_GAL) — GAL band 60-95 */
    eph.a = sqrt_a * sqrt_a;
    eph.tgd[1] = 0.0; /* BGD E5b/E1 */
    eph.iode = iod0;
    eph.iodc = iod0;
    eph.svh = (e5a_hs << 4) | (e5a_dvs << 3);
    eph.ttr = gst2time(week0, tow0);
    let tt = gst2time(week0, eph.toes).timediff(&eph.ttr);
    if tt > 302400.0 {
        week0 -= 1; /* week consistent with toe */
    } else if tt < -302400.0 {
        week0 += 1;
    }
    eph.toe = gst2time(week0, eph.toes);
    eph.toc = gst2time(week0, toc);
    eph.week = week0 + 1024;
    eph.code = 1 << 8; /* F/NAV: af0-af2,Toc,SISA for E5a,E1 */
    eph.type_ = 1; /* ephemeris type = F/NAV */
    Some(eph)
}

/// fidelity: decode_gal_fnav_ion — page type 1 iono parameters
fn decode_gal_fnav_ion(buff: &[u8]) -> Option<[f64; 4]> {
    let mut i = 0usize;
    if getbitu(buff, i, 6) != 1 {
        return None;
    }
    i += 6 + 6 + 10 + 14 + 31 + 21 + 6 + 8;
    let mut ion = [0.0; 4];
    ion[0] = getbitu(buff, i, 11) as f64 * 0.25;
    i += 11;
    ion[1] = getbits(buff, i, 11) as f64 * P2_8;
    i += 11;
    ion[2] = getbits(buff, i, 14) as f64 * P2_15;
    i += 14;
    ion[3] = getbitu(buff, i, 5) as f64;
    Some(ion)
}

/// fidelity: decode_gal_fnav_utc — page type 4 UTC parameters
fn decode_gal_fnav_utc(buff: &[u8]) -> Option<[f64; 8]> {
    let mut i = 93 * 8;
    if getbitu(buff, i, 6) != 4 {
        return None;
    }
    i += 6 + 10 + 16 + 16;
    let mut utc = [0.0; 8];
    utc[0] = getbits(buff, i, 32) as f64 * P2_30;
    i += 32;
    utc[1] = getbits(buff, i, 24) as f64 * P2_50;
    i += 24;
    utc[4] = getbits(buff, i, 8) as f64;
    i += 8;
    utc[2] = getbitu(buff, i, 8) as f64 * 3600.0;
    i += 8;
    utc[3] = getbitu(buff, i, 8) as f64;
    i += 8;
    utc[5] = getbitu(buff, i, 8) as f64;
    i += 8;
    utc[6] = getbitu(buff, i, 3) as f64;
    i += 3;
    utc[7] = getbits(buff, i, 8) as f64;
    Some(utc)
}

/// fidelity: decode_gal_fnav — buff[0..124] four 31-byte pages
pub fn decode_gal_fnav(buff: &[u8]) -> Option<(Eph, [f64; 4], [f64; 8])> {
    let eph = decode_gal_fnav_eph(buff)?;
    let ion = decode_gal_fnav_ion(buff)?;
    let utc = decode_gal_fnav_utc(buff)?;
    Some((eph, ion, utc))
}

/// fidelity: adj_utcweek — resolve the 8-bit broadcast week numbers of the
/// UTC parameter set against the current receiver time (256-week rollover)
pub fn adj_utcweek(time: Gtime, utc: &mut [f64; 8]) {
    let week = time.gpst_week();
    utc[3] += ((week / 256) * 256) as f64;
    if utc[3] < (week - 127) as f64 {
        utc[3] += 256.0;
    } else if utc[3] > (week + 127) as f64 {
        utc[3] -= 256.0;
    }
    utc[5] += utc[3] / 256.0 * 256.0;
    if utc[5] < utc[3] - 127.0 {
        utc[5] += 256.0;
    } else if utc[5] > utc[3] + 127.0 {
        utc[5] -= 256.0;
    }
}
