//! fidelity: mrtk_rcvraw.c decode_irn_eph/decode_irn_ion/decode_irn_utc —
//! NavIC/IRNSS four-subframe raw navigation bit decoders.

use crate::eph::Eph;
use mrtk_core::time::{timeget, Gtime};

#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;
#[allow(clippy::excessive_precision)]
const P2_19: f64 = 1.907348632812500E-06;
#[allow(clippy::excessive_precision)]
const P2_24: f64 = 5.960464477539063E-08;
#[allow(clippy::excessive_precision)]
const P2_27: f64 = 7.450580596923828E-09;
#[allow(clippy::excessive_precision)]
const P2_28: f64 = 3.725290298461914E-09;
#[allow(clippy::excessive_precision)]
const P2_30: f64 = 9.313225746154785E-10;
#[allow(clippy::excessive_precision)]
const P2_31: f64 = 4.656612873077393E-10;
#[allow(clippy::excessive_precision)]
const P2_33: f64 = 1.164153218269348E-10;
#[allow(clippy::excessive_precision)]
const P2_35: f64 = 2.910383045673370E-11;
#[allow(clippy::excessive_precision)]
const P2_41: f64 = 4.547473508864641E-13;
#[allow(clippy::excessive_precision)]
const P2_43: f64 = 1.136868377216160E-13;
#[allow(clippy::excessive_precision)]
const P2_51: f64 = 4.440892098500626E-16;
#[allow(clippy::excessive_precision)]
const P2_55: f64 = 2.775557561562891E-17;
#[allow(clippy::excessive_precision)]
const P2_68: f64 = 3.388131789017201E-21;
const P2P11: f64 = 2048.0;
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
        bits = (bits << 1) | b as u32;
    }
    bits
}

fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let bits = getbitu(buff, pos, len);
    if len == 0 || len >= 32 || bits & (1u32 << (len - 1)) == 0 {
        bits as i32
    } else {
        (bits | (!0u32 << len)) as i32
    }
}

fn adjgpsweek(week: i32) -> i32 {
    let (mut w, _) = timeget().utc2gpst().time2gpst();
    if w < 1560 {
        w = 1560;
    }
    week + (((w as i64) - week as i64 + 1) / 1024 * 1024) as i32
}

/// fidelity: decode_irn_eph — NavIC/IRNSS subframes 1-2. `week` is expanded
/// against the process-global replay clock exactly as upstream adjgpsweek.
pub fn decode_irn_eph(buff: &[u8]) -> Option<Eph> {
    let mut eph = Eph::default();
    let mut i = 8usize;
    let tow1 = getbitu(buff, i, 17) as f64 * 12.0;
    i += 17 + 2;
    let id1 = getbitu(buff, i, 2);
    i += 2 + 1;
    let week10 = getbitu(buff, i, 10) as i32;
    i += 10;
    eph.f0 = getbits(buff, i, 22) as f64 * P2_31;
    i += 22;
    eph.f1 = getbits(buff, i, 16) as f64 * P2_43;
    i += 16;
    eph.f2 = getbits(buff, i, 8) as f64 * P2_55;
    i += 8;
    eph.sva = getbitu(buff, i, 4) as i32;
    i += 4;
    let toc = getbitu(buff, i, 16) as f64 * 16.0;
    i += 16;
    eph.tgd[0] = getbits(buff, i, 8) as f64 * P2_31;
    i += 8;
    eph.deln = getbits(buff, i, 22) as f64 * P2_41 * SC2RAD;
    i += 22;
    eph.iode = getbitu(buff, i, 8) as i32;
    i += 8 + 10;
    eph.svh = getbitu(buff, i, 2) as i32;
    i += 2;
    eph.cuc = getbits(buff, i, 15) as f64 * P2_28;
    i += 15;
    eph.cus = getbits(buff, i, 15) as f64 * P2_28;
    i += 15;
    eph.cic = getbits(buff, i, 15) as f64 * P2_28;
    i += 15;
    eph.cis = getbits(buff, i, 15) as f64 * P2_28;
    i += 15;
    eph.crc = getbits(buff, i, 15) as f64 * 0.0625;
    i += 15;
    eph.crs = getbits(buff, i, 15) as f64 * 0.0625;
    i += 15;
    eph.idot = getbits(buff, i, 14) as f64 * P2_43 * SC2RAD;

    i = 8 * 37 + 8;
    let tow2 = getbitu(buff, i, 17) as f64 * 12.0;
    i += 17 + 2;
    let id2 = getbitu(buff, i, 2);
    i += 2 + 1;
    eph.m0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.toes = getbitu(buff, i, 16) as f64 * 16.0;
    i += 16;
    eph.e = getbitu(buff, i, 32) as f64 * P2_33;
    i += 32;
    let sqrt_a = getbitu(buff, i, 32) as f64 * P2_19;
    i += 32;
    eph.omg0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omg = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;
    i += 32;
    eph.omgd = getbits(buff, i, 22) as f64 * P2_41 * SC2RAD;
    i += 22;
    eph.i0 = getbits(buff, i, 32) as f64 * P2_31 * SC2RAD;

    if id1 != 0 || id2 != 1 || tow1 + 12.0 != tow2 || toc != eph.toes {
        return None;
    }
    eph.a = sqrt_a * sqrt_a;
    eph.iodc = eph.iode;
    let mut week = adjgpsweek(week10);
    eph.week = week;
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = eph.toe;
    if tow1 < eph.toes - 302400.0 {
        week += 1;
    } else if tow1 > eph.toes + 302400.0 {
        week -= 1;
    }
    eph.ttr = Gtime::gpst(week, tow1);
    eph.type_ = 0;
    Some(eph)
}

/// fidelity: decode_irn_ion — message id 11 in subframe 3 or 4.
pub fn decode_irn_ion(buff: &[u8]) -> Option<[f64; 8]> {
    let id3 = getbitu(buff, 8 * 37 * 2 + 30, 6);
    let id4 = getbitu(buff, 8 * 37 * 3 + 30, 6);
    let mut i = if id3 == 11 {
        8 * 37 * 2 + 174
    } else if id4 == 11 {
        8 * 37 * 3 + 174
    } else {
        return None;
    };
    let mut ion = [0.0; 8];
    ion[0] = getbits(buff, i, 8) as f64 * P2_30;
    i += 8;
    ion[1] = getbits(buff, i, 8) as f64 * P2_27;
    i += 8;
    ion[2] = getbits(buff, i, 8) as f64 * P2_24;
    i += 8;
    ion[3] = getbits(buff, i, 8) as f64 * P2_24;
    i += 8;
    ion[4] = getbits(buff, i, 8) as f64 * P2P11;
    i += 8;
    ion[5] = getbits(buff, i, 8) as f64 * P2P14;
    i += 8;
    ion[6] = getbits(buff, i, 8) as f64 * P2P16;
    i += 8;
    ion[7] = getbits(buff, i, 8) as f64 * P2P16;
    Some(ion)
}

/// fidelity: decode_irn_utc — message id 9 or 26 in subframe 3 or 4.
/// Upstream's subframe-4 branch repeats `id3 == 26` rather than testing
/// `id4 == 26`; that condition is mirrored as an upstream quirk.
pub fn decode_irn_utc(buff: &[u8]) -> Option<[f64; 9]> {
    let id3 = getbitu(buff, 8 * 37 * 2 + 30, 6);
    let id4 = getbitu(buff, 8 * 37 * 3 + 30, 6);
    let mut i = if id3 == 9 || id3 == 26 {
        8 * 37 * 2 + 36
    } else if id4 == 9 || id3 == 26 {
        8 * 37 * 3 + 36
    } else {
        return None;
    };
    let mut utc = [0.0; 9];
    utc[0] = getbits(buff, i, 16) as f64 * P2_35;
    i += 16;
    utc[1] = getbits(buff, i, 13) as f64 * P2_51;
    i += 13;
    utc[8] = getbits(buff, i, 7) as f64 * P2_68;
    i += 7;
    utc[4] = getbits(buff, i, 8) as f64;
    i += 8;
    utc[2] = getbitu(buff, i, 16) as f64 * 16.0;
    i += 16;
    utc[3] = getbitu(buff, i, 10) as f64;
    i += 10;
    utc[5] = getbitu(buff, i, 10) as f64;
    i += 10;
    utc[6] = getbitu(buff, i, 4) as f64;
    i += 4;
    utc[7] = getbits(buff, i, 8) as f64;
    Some(utc)
}
