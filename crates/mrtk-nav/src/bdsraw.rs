//! fidelity: mrtk_rcvraw.c decode_bds_d1/decode_bds_d2 — BeiDou raw D1/D2
//! subframe bit decoders used by receiver-protocol navigation lanes.

use crate::eph::Eph;
use mrtk_core::time::Gtime;

#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;
#[allow(clippy::excessive_precision)]
const P2_6: f64 = 0.015625;
#[allow(clippy::excessive_precision)]
const P2_19: f64 = 1.907348632812500E-06;
#[allow(clippy::excessive_precision)]
const P2_24: f64 = 5.960464477539063E-08;
#[allow(clippy::excessive_precision)]
const P2_27: f64 = 7.450580596923828E-09;
#[allow(clippy::excessive_precision)]
const P2_30: f64 = 9.313225746154785E-10;
#[allow(clippy::excessive_precision)]
const P2_31: f64 = 4.656612873077393E-10;
#[allow(clippy::excessive_precision)]
const P2_33: f64 = 1.164153218269348E-10;
#[allow(clippy::excessive_precision)]
const P2_43: f64 = 1.136868377216160E-13;
#[allow(clippy::excessive_precision)]
const P2_50: f64 = 8.881784197001252E-16;
#[allow(clippy::excessive_precision)]
const P2_66: f64 = 1.355252715606881E-20;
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

fn getbitu2(buff: &[u8], p1: usize, l1: usize, p2: usize, l2: usize) -> u32 {
    (getbitu(buff, p1, l1) << l2).wrapping_add(getbitu(buff, p2, l2))
}

fn getbits2(buff: &[u8], p1: usize, l1: usize, p2: usize, l2: usize) -> i32 {
    if getbitu(buff, p1, 1) != 0 {
        ((getbits(buff, p1, l1) as u32) << l2).wrapping_add(getbitu(buff, p2, l2)) as i32
    } else {
        getbitu2(buff, p1, l1, p2, l2) as i32
    }
}

fn getbitu3(buff: &[u8], p1: usize, l1: usize, p2: usize, l2: usize, p3: usize, l3: usize) -> u32 {
    (getbitu(buff, p1, l1) << (l2 + l3))
        .wrapping_add(getbitu(buff, p2, l2) << l3)
        .wrapping_add(getbitu(buff, p3, l3))
}

fn getbits3(buff: &[u8], p1: usize, l1: usize, p2: usize, l2: usize, p3: usize, l3: usize) -> i32 {
    if getbitu(buff, p1, 1) != 0 {
        ((getbits(buff, p1, l1) as u32) << (l2 + l3))
            .wrapping_add(getbitu(buff, p2, l2) << l3)
            .wrapping_add(getbitu(buff, p3, l3)) as i32
    } else {
        getbitu3(buff, p1, l1, p2, l2, p3, l3) as i32
    }
}

fn merge_two_u(a: u32, b: u32, n: usize) -> u32 {
    (a << n).wrapping_add(b)
}

fn merge_two_s(a: i32, b: u32, n: usize) -> i32 {
    ((a as u32) << n).wrapping_add(b) as i32
}

/// fidelity: decode_bds_d1_eph — IGSO/MEO subframes 1-3. `week` remains the
/// broadcast BDT week while toe/toc/ttr are converted to GPST, as upstream.
pub fn decode_bds_d1_eph(buff: &[u8]) -> Option<Eph> {
    let mut eph = Eph::default();
    let mut i = 0usize;
    let frn1 = getbitu(buff, i + 15, 3);
    let sow1 = getbitu2(buff, i + 18, 8, i + 30, 12);
    eph.svh = getbitu(buff, i + 42, 1) as i32;
    eph.iodc = getbitu(buff, i + 43, 5) as i32;
    eph.sva = getbitu(buff, i + 48, 4) as i32;
    eph.week = getbitu(buff, i + 60, 13) as i32;
    let toc_bds = getbitu2(buff, i + 73, 9, i + 90, 8) as f64 * 8.0;
    eph.tgd[0] = getbits(buff, i + 98, 10) as f64 * 0.1 * 1e-9;
    eph.tgd[1] = getbits2(buff, i + 108, 4, i + 120, 6) as f64 * 0.1 * 1e-9;
    eph.f2 = getbits(buff, i + 214, 11) as f64 * P2_66;
    eph.f0 = getbits2(buff, i + 225, 7, i + 240, 17) as f64 * P2_33;
    eph.f1 = getbits2(buff, i + 257, 5, i + 270, 17) as f64 * P2_50;
    eph.iode = getbitu(buff, i + 287, 5) as i32;

    i = 8 * 38;
    let frn2 = getbitu(buff, i + 15, 3);
    let sow2 = getbitu2(buff, i + 18, 8, i + 30, 12);
    eph.deln = getbits2(buff, i + 42, 10, i + 60, 6) as f64 * P2_43 * SC2RAD;
    eph.cuc = getbits2(buff, i + 66, 16, i + 90, 2) as f64 * P2_31;
    eph.m0 = getbits2(buff, i + 92, 20, i + 120, 12) as f64 * P2_31 * SC2RAD;
    eph.e = getbitu2(buff, i + 132, 10, i + 150, 22) as f64 * P2_33;
    eph.cus = getbits(buff, i + 180, 18) as f64 * P2_31;
    eph.crc = getbits2(buff, i + 198, 4, i + 210, 14) as f64 * P2_6;
    eph.crs = getbits2(buff, i + 224, 8, i + 240, 10) as f64 * P2_6;
    let sqrt_a = getbitu2(buff, i + 250, 12, i + 270, 20) as f64 * P2_19;
    let toe1 = getbitu(buff, i + 290, 2);
    eph.a = sqrt_a * sqrt_a;

    i = 8 * 38 * 2;
    let frn3 = getbitu(buff, i + 15, 3);
    let sow3 = getbitu2(buff, i + 18, 8, i + 30, 12);
    let toe2 = getbitu2(buff, i + 42, 10, i + 60, 5);
    eph.i0 = getbits2(buff, i + 65, 17, i + 90, 15) as f64 * P2_31 * SC2RAD;
    eph.cic = getbits2(buff, i + 105, 7, i + 120, 11) as f64 * P2_31;
    eph.omgd = getbits2(buff, i + 131, 11, i + 150, 13) as f64 * P2_43 * SC2RAD;
    eph.cis = getbits2(buff, i + 163, 9, i + 180, 9) as f64 * P2_31;
    eph.idot = getbits2(buff, i + 189, 13, i + 210, 1) as f64 * P2_43 * SC2RAD;
    eph.omg0 = getbits2(buff, i + 211, 21, i + 240, 11) as f64 * P2_31 * SC2RAD;
    eph.omg = getbits2(buff, i + 251, 11, i + 270, 21) as f64 * P2_31 * SC2RAD;
    eph.toes = merge_two_u(toe1, toe2, 15) as f64 * 8.0;

    if frn1 != 1 || frn2 != 2 || frn3 != 3 {
        return None;
    }
    if sow2 != sow1 + 6 || sow3 != sow2 + 6 {
        return None;
    }
    if toc_bds != eph.toes {
        return None;
    }
    eph.ttr = Gtime::bdt(eph.week, sow1 as f64).bdt2gpst();
    if eph.toes > sow1 as f64 + 302400.0 {
        eph.week += 1;
    } else if eph.toes < sow1 as f64 - 302400.0 {
        eph.week -= 1;
    }
    eph.toe = Gtime::bdt(eph.week, eph.toes).bdt2gpst();
    eph.toc = Gtime::bdt(eph.week, toc_bds).bdt2gpst();
    eph.code = 0;
    eph.flag = 1;
    eph.type_ = 0;
    Some(eph)
}

/// fidelity: decode_bds_d2_eph — GEO subframe 1 pages 1/3-10. The upstream
/// decoder validates page numbering, 6/3-second SOW cadence, and toc=toes.
pub fn decode_bds_d2_eph(buff: &[u8]) -> Option<Eph> {
    let mut eph = Eph::default();
    let mut i = 0usize;
    let pgn1 = getbitu(buff, i + 42, 4);
    let sow1 = getbitu2(buff, i + 18, 8, i + 30, 12);
    eph.svh = getbitu(buff, i + 46, 1) as i32;
    eph.iodc = getbitu(buff, i + 47, 5) as i32;
    eph.sva = getbitu(buff, i + 60, 4) as i32;
    eph.week = getbitu(buff, i + 64, 13) as i32;
    let toc_bds = getbitu2(buff, i + 77, 5, i + 90, 12) as f64 * 8.0;
    eph.tgd[0] = getbits(buff, i + 102, 10) as f64 * 0.1 * 1e-9;
    eph.tgd[1] = getbits(buff, i + 120, 10) as f64 * 0.1 * 1e-9;

    i = 8 * 38 * 2;
    let pgn3 = getbitu(buff, i + 42, 4);
    let sow3 = getbitu2(buff, i + 18, 8, i + 30, 12);
    eph.f0 = getbits2(buff, i + 100, 12, i + 120, 12) as f64 * P2_33;
    let f1p3 = getbits(buff, i + 132, 4);

    i = 8 * 38 * 3;
    let pgn4 = getbitu(buff, i + 42, 4);
    let sow4 = getbitu2(buff, i + 18, 8, i + 30, 12);
    let f1p4 = getbitu2(buff, i + 46, 6, i + 60, 12);
    eph.f2 = getbits2(buff, i + 72, 10, i + 90, 1) as f64 * P2_66;
    eph.iode = getbitu(buff, i + 91, 5) as i32;
    eph.deln = getbits(buff, i + 96, 16) as f64 * P2_43 * SC2RAD;
    let cucp4 = getbits(buff, i + 120, 14);

    i = 8 * 38 * 4;
    let pgn5 = getbitu(buff, i + 42, 4);
    let sow5 = getbitu2(buff, i + 18, 8, i + 30, 12);
    let cucp5 = getbitu(buff, i + 46, 4);
    eph.m0 = getbits3(buff, i + 50, 2, i + 60, 22, i + 90, 8) as f64 * P2_31 * SC2RAD;
    eph.cus = getbits2(buff, i + 98, 14, i + 120, 4) as f64 * P2_31;
    let ep5 = getbits(buff, i + 124, 10);

    i = 8 * 38 * 5;
    let pgn6 = getbitu(buff, i + 42, 4);
    let sow6 = getbitu2(buff, i + 18, 8, i + 30, 12);
    let ep6 = getbitu2(buff, i + 46, 6, i + 60, 16);
    let sqrt_a = getbitu3(buff, i + 76, 6, i + 90, 22, i + 120, 4) as f64 * P2_19;
    let cicp6 = getbits(buff, i + 124, 10);
    eph.a = sqrt_a * sqrt_a;

    i = 8 * 38 * 6;
    let pgn7 = getbitu(buff, i + 42, 4);
    let sow7 = getbitu2(buff, i + 18, 8, i + 30, 12);
    let cicp7 = getbitu2(buff, i + 46, 6, i + 60, 2);
    eph.cis = getbits(buff, i + 62, 18) as f64 * P2_31;
    eph.toes = getbitu2(buff, i + 80, 2, i + 90, 15) as f64 * 8.0;
    let i0p7 = getbits2(buff, i + 105, 7, i + 120, 14);

    i = 8 * 38 * 7;
    let pgn8 = getbitu(buff, i + 42, 4);
    let sow8 = getbitu2(buff, i + 18, 8, i + 30, 12);
    let i0p8 = getbitu2(buff, i + 46, 6, i + 60, 5);
    eph.crc = getbits2(buff, i + 65, 17, i + 90, 1) as f64 * P2_6;
    eph.crs = getbits(buff, i + 91, 18) as f64 * P2_6;
    let omgdp8 = getbits2(buff, i + 109, 3, i + 120, 16);

    i = 8 * 38 * 8;
    let pgn9 = getbitu(buff, i + 42, 4);
    let sow9 = getbitu2(buff, i + 18, 8, i + 30, 12);
    let omgdp9 = getbitu(buff, i + 46, 5);
    eph.omg0 = getbits3(buff, i + 51, 1, i + 60, 22, i + 90, 9) as f64 * P2_31 * SC2RAD;
    let omgp9 = getbits2(buff, i + 99, 13, i + 120, 14);

    i = 8 * 38 * 9;
    let pgn10 = getbitu(buff, i + 42, 4);
    let sow10 = getbitu2(buff, i + 18, 8, i + 30, 12);
    let omgp10 = getbitu(buff, i + 46, 5);
    eph.idot = getbits2(buff, i + 51, 1, i + 60, 13) as f64 * P2_43 * SC2RAD;

    if pgn1 != 1
        || pgn3 != 3
        || pgn4 != 4
        || pgn5 != 5
        || pgn6 != 6
        || pgn7 != 7
        || pgn8 != 8
        || pgn9 != 9
        || pgn10 != 10
    {
        return None;
    }
    if sow3 != sow1 + 6
        || sow4 != sow3 + 3
        || sow5 != sow4 + 3
        || sow6 != sow5 + 3
        || sow7 != sow6 + 3
        || sow8 != sow7 + 3
        || sow9 != sow8 + 3
        || sow10 != sow9 + 3
    {
        return None;
    }
    if toc_bds != eph.toes {
        return None;
    }
    eph.f1 = merge_two_s(f1p3, f1p4, 18) as f64 * P2_50;
    eph.cuc = merge_two_s(cucp4, cucp5, 4) as f64 * P2_31;
    eph.e = merge_two_s(ep5, ep6, 22) as f64 * P2_33;
    eph.cic = merge_two_s(cicp6, cicp7, 8) as f64 * P2_31;
    eph.i0 = merge_two_s(i0p7, i0p8, 11) as f64 * P2_31 * SC2RAD;
    eph.omgd = merge_two_s(omgdp8, omgdp9, 5) as f64 * P2_43 * SC2RAD;
    eph.omg = merge_two_s(omgp9, omgp10, 5) as f64 * P2_31 * SC2RAD;

    eph.ttr = Gtime::bdt(eph.week, sow1 as f64).bdt2gpst();
    if eph.toes > sow1 as f64 + 302400.0 {
        eph.week += 1;
    } else if eph.toes < sow1 as f64 - 302400.0 {
        eph.week -= 1;
    }
    eph.toe = Gtime::bdt(eph.week, eph.toes).bdt2gpst();
    eph.toc = Gtime::bdt(eph.week, toc_bds).bdt2gpst();
    eph.code = 0;
    eph.flag = 2;
    eph.type_ = 1;
    Some(eph)
}

/// fidelity: decode_bds_d2_utc — GEO subframe 5 page 102 plus page1 week.
pub fn decode_bds_d2_utc(buff: &[u8]) -> Option<[f64; 8]> {
    let i = 8 * 38 * 10;
    if getbitu(buff, 15, 3) != 1 || getbitu(buff, 42, 4) != 1 {
        return None;
    }
    if getbitu(buff, i + 15, 3) != 5 || getbitu(buff, i + 43, 7) != 102 {
        return None;
    }
    let mut utc = [0.0; 8];
    utc[4] = getbits2(buff, i + 50, 2, i + 60, 6) as f64;
    utc[7] = getbits(buff, i + 66, 8) as f64;
    utc[5] = getbitu(buff, i + 74, 8) as f64;
    utc[0] = getbits2(buff, i + 90, 22, i + 120, 10) as f64 * P2_30;
    utc[1] = getbits2(buff, i + 130, 12, i + 150, 12) as f64 * P2_50;
    utc[6] = getbitu(buff, i + 162, 8) as f64;
    utc[2] = getbitu2(buff, i + 18, 8, i + 30, 12) as f64;
    utc[3] = getbitu(buff, 64, 13) as f64;
    Some(utc)
}

/// fidelity: decode_bds_d1_ion — subframe 1 Klobuchar parameters.
pub fn decode_bds_d1_ion(buff: &[u8]) -> Option<[f64; 8]> {
    if getbitu(buff, 15, 3) != 1 {
        return None;
    }
    let mut ion = [0.0; 8];
    ion[0] = getbits(buff, 126, 8) as f64 * P2_30;
    ion[1] = getbits(buff, 134, 8) as f64 * P2_27;
    ion[2] = getbits(buff, 150, 8) as f64 * P2_24;
    ion[3] = getbits(buff, 158, 8) as f64 * P2_24;
    ion[4] = getbits2(buff, 166, 6, 180, 2) as f64 * P2P11;
    ion[5] = getbits(buff, 182, 8) as f64 * P2P14;
    ion[6] = getbits(buff, 190, 8) as f64 * P2P16;
    ion[7] = getbits2(buff, 198, 4, 210, 4) as f64 * P2P16;
    Some(ion)
}

/// fidelity: decode_bds_d1_utc — subframe 5 page 10 UTC parameters.
pub fn decode_bds_d1_utc(buff: &[u8]) -> Option<[f64; 8]> {
    let i = 8 * 38 * 4;
    if getbitu(buff, 15, 3) != 1 {
        return None;
    }
    if getbitu(buff, i + 15, 3) != 5 || getbitu(buff, i + 43, 7) != 10 {
        return None;
    }
    let mut utc = [0.0; 8];
    utc[4] = getbits2(buff, i + 50, 2, i + 60, 6) as f64;
    utc[7] = getbits(buff, i + 66, 8) as f64;
    utc[5] = getbitu(buff, i + 74, 8) as f64;
    utc[0] = getbits2(buff, i + 90, 22, i + 120, 10) as f64 * P2_30;
    utc[1] = getbits2(buff, i + 130, 12, i + 150, 12) as f64 * P2_50;
    utc[6] = getbitu(buff, i + 162, 8) as f64;
    utc[2] = getbitu2(buff, i + 18, 8, i + 30, 12) as f64;
    utc[3] = getbitu(buff, 60, 13) as f64;
    Some(utc)
}
