//! fidelity: mrtk_rcvraw.c decode_frame_eph — GPS/QZSS LNAV ephemeris from
//! subframes 1-3 (30 bytes each, parity stripped), id/iode consistency gates,
//! week adjustment against the subframe-1 transmission tow

use crate::eph::Eph;
use mrtk_core::time::Gtime;

#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;
#[allow(clippy::excessive_precision)]
const P2_5: f64 = 0.03125;
#[allow(clippy::excessive_precision)]
const P2_19: f64 = 1.907348632812500E-06;
#[allow(clippy::excessive_precision)]
const P2_29: f64 = 1.862645149230957E-09;
#[allow(clippy::excessive_precision)]
const P2_31: f64 = 4.656612873077393E-10;
#[allow(clippy::excessive_precision)]
const P2_33: f64 = 1.164153218269348E-10;
#[allow(clippy::excessive_precision)]
const P2_43: f64 = 1.136868377216160E-13;
#[allow(clippy::excessive_precision)]
const P2_55: f64 = 2.775557561562891E-17;
#[allow(clippy::excessive_precision)]
const P2_50: f64 = 8.881784197001252E-16;
#[allow(clippy::excessive_precision)]
const P2_30: f64 = 9.313225746154785E-10;
#[allow(clippy::excessive_precision)]
const P2_27: f64 = 7.450580596923828E-09;
#[allow(clippy::excessive_precision)]
const P2_24: f64 = 5.960464477539063E-08;
const P2P11: f64 = 2048.0;
const P2P12: f64 = 4096.0;
const P2P14: f64 = 16384.0;
const P2P16: f64 = 65536.0;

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

/// fidelity: decode_frame_eph — returns the decoded ephemeris or None on
/// id/iode inconsistency. `adjgpsweek` is injected: upstream resolves the
/// 10-bit broadcast week against the current system time
pub fn decode_frame_eph<F: FnOnce(i32) -> i32>(buff: &[u8], adjgpsweek: F) -> Option<Eph> {
    let mut eph = Eph::default();
    /* subframe 1 */
    let mut i = 24usize;
    let tow1 = getbitu(buff, i, 17) as f64 * 6.0;
    i += 17 + 2;
    let id1 = getbitu(buff, i, 3) as i32;
    i += 3 + 2;
    let week = getbitu(buff, i, 10) as i32;
    i += 10;
    eph.code = getbitu(buff, i, 2) as i32;
    i += 2;
    eph.sva = getbitu(buff, i, 4) as i32;
    i += 4; /* ura index */
    eph.svh = getbitu(buff, i, 6) as i32;
    i += 6;
    let iodc0 = getbitu(buff, i, 2) as i32;
    i += 2;
    eph.flag = getbitu(buff, i, 1) as i32;
    i += 1 + 87;
    let tgd = getbits(buff, i, 8);
    i += 8;
    let iodc1 = getbitu(buff, i, 8) as i32;
    i += 8;
    let toc = getbitu(buff, i, 16) as f64 * 16.0;
    i += 16;
    eph.f2 = getbits(buff, i, 8) as f64 * P2_55;
    i += 8;
    eph.f1 = getbits(buff, i, 16) as f64 * P2_43;
    i += 16;
    eph.f0 = getbits(buff, i, 22) as f64 * P2_31;
    /* subframe 2 */
    i = 240 + 24;
    let _tow2 = getbitu(buff, i, 17) as f64 * 6.0;
    i += 17 + 2;
    let id2 = getbitu(buff, i, 3) as i32;
    i += 3 + 2;
    eph.iode = getbitu(buff, i, 8) as i32;
    i += 8;
    eph.crs = getbits(buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.deln = getbits(buff, i, 16) as f64 * P2_43 * SC2RAD;
    i += 16;
    eph.m0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cuc = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.e = getbitu(buff, i, 32) as f64 * P2_33;
    i += 32;
    eph.cus = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    let sqrt_a = getbitu(buff, i, 32) as f64 * P2_19;
    i += 32;
    eph.toes = getbitu(buff, i, 16) as f64 * 16.0;
    i += 16;
    eph.fit = if getbitu(buff, i, 1) != 0 { 0.0 } else { 4.0 }; /* 0:4hr,1:>4hr */
    /* subframe 3 */
    i = 240 * 2 + 24;
    let _tow3 = getbitu(buff, i, 17) as f64 * 6.0;
    i += 17 + 2;
    let id3 = getbitu(buff, i, 3) as i32;
    i += 3 + 2;
    eph.cic = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.omg0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.cis = getbits(buff, i, 16) as f64 * P2_29;
    i += 16;
    eph.i0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.crc = getbits(buff, i, 16) as f64 * P2_5;
    i += 16;
    eph.omg = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omgd = getbits(buff, i, 24) as f64 * P2_43 * SC2RAD;
    i += 24;
    let iode = getbitu(buff, i, 8) as i32;
    i += 8;
    eph.idot = getbits(buff, i, 14) as f64 * P2_43 * SC2RAD;
    eph.a = sqrt_a * sqrt_a;
    eph.iodc = (iodc0 << 8) + iodc1;
    eph.tgd[0] = if tgd == -128 { 0.0 } else { tgd as f64 * P2_31 }; /* ref [4] */
    /* test subframe ids */
    if id1 != 1 || id2 != 2 || id3 != 3 {
        return None;
    }
    /* test iode and iodc consistency */
    if iode != eph.iode || iode != (eph.iodc & 0xFF) {
        return None;
    }
    eph.week = adjgpsweek(week);
    eph.ttr = Gtime::gpst(eph.week, tow1);
    if eph.toes < tow1 - 302400.0 {
        eph.week += 1;
    } else if eph.toes > tow1 + 302400.0 {
        eph.week -= 1;
    }
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = Gtime::gpst(eph.week, toc);
    eph.type_ = 0; /* ephemeris type = LNAV */
    Some(eph)
}

/// fidelity: decode_frame_ion — GPS/QZSS LNAV page-18 ionosphere parameters
pub fn decode_frame_ion(buff: &[u8]) -> Option<[f64; 8]> {
    for frm in 4..=5usize {
        let base = (frm - 1) * 30;
        if buff.len() < base + 30 {
            continue;
        }
        let sub = &buff[base..];
        if frm == 5 && getbitu(sub, 48, 2) == 1 {
            continue;
        }
        if getbitu(sub, 43, 3) != frm as u32 || getbitu(sub, 50, 6) != 56 {
            continue;
        }
        let mut i = 56usize;
        let mut ion = [0.0; 8];
        ion[0] = getbits(sub, i, 8) as f64 * P2_30;
        i += 8;
        ion[1] = getbits(sub, i, 8) as f64 * P2_27;
        i += 8;
        ion[2] = getbits(sub, i, 8) as f64 * P2_24;
        i += 8;
        ion[3] = getbits(sub, i, 8) as f64 * P2_24;
        i += 8;
        ion[4] = getbits(sub, i, 8) as f64 * P2P11;
        i += 8;
        ion[5] = getbits(sub, i, 8) as f64 * P2P14;
        i += 8;
        ion[6] = getbits(sub, i, 8) as f64 * P2P16;
        i += 8;
        ion[7] = getbits(sub, i, 8) as f64 * P2P16;
        return Some(ion);
    }
    None
}

/// fidelity: decode_frame_utc — GPS/QZSS LNAV page-18 UTC parameters
pub fn decode_frame_utc(buff: &[u8]) -> Option<[f64; 8]> {
    for frm in 4..=5usize {
        let base = (frm - 1) * 30;
        if buff.len() < base + 30 {
            continue;
        }
        let sub = &buff[base..];
        if frm == 5 && getbitu(sub, 48, 2) == 1 {
            continue;
        }
        if getbitu(sub, 43, 3) != frm as u32 || getbitu(sub, 50, 6) != 56 {
            continue;
        }
        let mut i = 120usize;
        let mut utc = [0.0; 8];
        utc[1] = getbits(sub, i, 24) as f64 * P2_50;
        i += 24;
        utc[0] = getbits(sub, i, 32) as f64 * P2_30;
        i += 32;
        utc[2] = getbitu(sub, i, 8) as f64 * P2P12;
        i += 8;
        utc[3] = getbitu(sub, i, 8) as f64;
        i += 8;
        utc[4] = getbits(sub, i, 8) as f64;
        i += 8;
        utc[5] = getbitu(sub, i, 8) as f64;
        i += 8;
        utc[6] = getbitu(sub, i, 8) as f64;
        i += 8;
        utc[7] = getbits(sub, i, 8) as f64;
        return Some(utc);
    }
    None
}

/// fidelity: decode_frame ion+utc output pair — both page-18 decodes must hit
pub fn decode_frame_ionutc(buff: &[u8]) -> Option<([f64; 8], [f64; 8])> {
    Some((decode_frame_ion(buff)?, decode_frame_utc(buff)?))
}

/// fidelity: receiver-local adj_utcweek — resolve 8-bit WNt/WN_LSF against
/// receiver time, including upstream's floating-point utc[3]/256*256 expression
pub fn adj_utcweek(time: Gtime, utc: &mut [f64; 8]) {
    let week = time.gpst_week();
    utc[3] += ((week / 256) * 256) as f64;
    if utc[3] < week as f64 - 127.0 {
        utc[3] += 256.0;
    } else if utc[3] > week as f64 + 127.0 {
        utc[3] -= 256.0;
    }
    utc[5] += utc[3] / 256.0 * 256.0;
    if utc[5] < utc[3] - 127.0 {
        utc[5] += 256.0;
    } else if utc[5] > utc[3] + 127.0 {
        utc[5] -= 256.0;
    }
}
