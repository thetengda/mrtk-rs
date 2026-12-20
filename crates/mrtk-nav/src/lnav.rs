//! fidelity: mrtk_rcvraw.c decode_frame_eph — GPS/QZSS LNAV ephemeris from
//! subframes 1-3 (30 bytes each, parity stripped), id/iode consistency gates,
//! week adjustment against the subframe-1 transmission tow

use crate::eph::Eph;
use mrtk_core::time::Gtime;

const SC2RAD: f64 = std::f64::consts::PI;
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
        (bits as i32) - (1i32 << len)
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
