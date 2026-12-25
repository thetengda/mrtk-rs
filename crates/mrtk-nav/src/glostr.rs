//! fidelity: mrtk_rcvraw.c decode_glostr_eph/decode_glostr_utc/decode_glostr —
//! GLONASS navigation data string assembly decode (ref [2] 4.7). Used by the
//! SBF GLORAWCA(4026) lane: the receiver ships raw 85-bit strings and the
//! tb-interval ephemeris iode derived here is what MADOCA SSR corrections
//! reference, unlike the decoded-navigation GLONav(4004) wire field.

use crate::eph::Geph;
use mrtk_core::time::Gtime;

#[allow(clippy::excessive_precision)]
const P2_11: f64 = 4.882812500000000E-04;
#[allow(clippy::excessive_precision)]
const P2_20: f64 = 9.536743164062500E-07;
#[allow(clippy::excessive_precision)]
const P2_30: f64 = 9.313225746154785E-10;
#[allow(clippy::excessive_precision)]
const P2_31: f64 = 4.656612873077393E-10;
#[allow(clippy::excessive_precision)]
const P2_40: f64 = 9.094947017729280E-13;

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

/// fidelity: getbitg — sign-magnitude bits (GLONASS navigation data)
fn getbitg(buff: &[u8], pos: usize, len: usize) -> f64 {
    let value = getbitu(buff, pos + 1, len - 1) as f64;
    if getbitu(buff, pos, 1) != 0 {
        -value
    } else {
        value
    }
}

/// fidelity: satno(SYS_GLO, slot) — canonical band layout GPS 1-32, GLO 33-59
fn satno_glo(slot: u32) -> i32 {
    if (1..=24).contains(&slot) {
        32 + slot as i32
    } else {
        0
    }
}

/// fidelity: test_glostr — GLONASS 85-bit navigation-string Hamming check.
/// The upstream 256-entry xor table is the parity of each byte, computed here
/// directly; the mask logic and unusual `(n == 2 && cs)` acceptance are exact.
pub fn test_glostr(buff: &[u8; 16]) -> bool {
    const MASK_HAMMING: [[u8; 11]; 8] = [
        [
            0x55, 0x55, 0x5A, 0xAA, 0xAA, 0xAA, 0xB5, 0x55, 0x6A, 0xD8, 0x08,
        ],
        [
            0x66, 0x66, 0x6C, 0xCC, 0xCC, 0xCC, 0xD9, 0x99, 0xB3, 0x68, 0x10,
        ],
        [
            0x87, 0x87, 0x8F, 0x0F, 0x0F, 0x0F, 0x1E, 0x1E, 0x3C, 0x70, 0x20,
        ],
        [
            0x07, 0xF8, 0x0F, 0xF0, 0x0F, 0xF0, 0x1F, 0xE0, 0x3F, 0x80, 0x40,
        ],
        [
            0xF8, 0x00, 0x0F, 0xFF, 0xF0, 0x00, 0x1F, 0xFF, 0xC0, 0x00, 0x80,
        ],
        [
            0x00, 0x00, 0x0F, 0xFF, 0xFF, 0xFF, 0xE0, 0x00, 0x00, 0x01, 0x00,
        ],
        [
            0xFF, 0xFF, 0xF0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00,
        ],
        [
            0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xF8,
        ],
    ];
    let mut n = 0usize;
    let mut cs = 0u8;
    for row in MASK_HAMMING {
        cs = 0;
        for j in 0..11 {
            cs ^= (buff[j] & row[j]).count_ones() as u8 & 1;
        }
        if cs != 0 {
            n += 1;
        }
    }
    n == 0 || (n == 2 && cs != 0)
}

/// fidelity: decode_glostr_eph — strings 1-4 of the assembled frame; expects
/// geph.tof preset to the frame time within half a day. Bit indexing treats
/// each 10-byte string slot as 80 contiguous bits exactly like upstream.
pub fn decode_glostr_eph(buff: &[u8], tof_ref: Gtime) -> Option<Geph> {
    let mut geph = Geph::default();
    let mut i = 1usize;

    /* string 1 */
    let frn1 = getbitu(buff, i, 4);
    i += 4 + 2;
    let p1 = getbitu(buff, i, 2);
    i += 2;
    let tk_h = getbitu(buff, i, 5) as f64;
    i += 5;
    let tk_m = getbitu(buff, i, 6) as f64;
    i += 6;
    let tk_s = getbitu(buff, i, 1) as f64 * 30.0;
    i += 1;
    geph.vel[0] = getbitg(buff, i, 24) * P2_20 * 1E3;
    i += 24;
    geph.acc[0] = getbitg(buff, i, 5) * P2_30 * 1E3;
    i += 5;
    geph.pos[0] = getbitg(buff, i, 27) * P2_11 * 1E3;
    i += 27 + 4;

    /* string 2 */
    let frn2 = getbitu(buff, i, 4);
    i += 4;
    let bn = getbitu(buff, i, 1) as i32;
    i += 1 + 2; /* MSB of Bn */
    let p2 = getbitu(buff, i, 1);
    i += 1;
    let tb = getbitu(buff, i, 7) as i32;
    i += 7 + 5;
    geph.vel[1] = getbitg(buff, i, 24) * P2_20 * 1E3;
    i += 24;
    geph.acc[1] = getbitg(buff, i, 5) * P2_30 * 1E3;
    i += 5;
    geph.pos[1] = getbitg(buff, i, 27) * P2_11 * 1E3;
    i += 27 + 4;

    /* string 3 */
    let frn3 = getbitu(buff, i, 4);
    i += 4;
    let p3 = getbitu(buff, i, 1);
    i += 1;
    geph.gamn = getbitg(buff, i, 11) * P2_40;
    i += 11 + 1;
    let p = getbitu(buff, i, 2);
    i += 2;
    let ln = getbitu(buff, i, 1) as i32;
    i += 1;
    geph.vel[2] = getbitg(buff, i, 24) * P2_20 * 1E3;
    i += 24;
    geph.acc[2] = getbitg(buff, i, 5) * P2_30 * 1E3;
    i += 5;
    geph.pos[2] = getbitg(buff, i, 27) * P2_11 * 1E3;
    i += 27 + 4;

    /* string 4 */
    let frn4 = getbitu(buff, i, 4);
    i += 4;
    geph.taun = getbitg(buff, i, 22) * P2_30;
    i += 22;
    geph.dtaun = getbitg(buff, i, 5) * P2_30;
    i += 5;
    geph.age = getbitu(buff, i, 5) as i32;
    i += 5 + 14; /* E_n */
    let p4 = getbitu(buff, i, 1);
    i += 1;
    geph.sva = getbitu(buff, i, 4) as i32;
    i += 4 + 3; /* F_T */
    let _nt = getbitu(buff, i, 11);
    i += 11;
    let slot = getbitu(buff, i, 5);
    i += 5;
    let m = getbitu(buff, i, 2);

    if frn1 != 1 || frn2 != 2 || frn3 != 3 || frn4 != 4 {
        return None;
    }
    geph.sat = satno_glo(slot);
    if geph.sat == 0 {
        return None;
    }
    geph.frq = 0; /* set default */
    geph.iode = tb;
    geph.svh = (ln << 3) + bn; /* extended SVH */
    geph.flags = ((m << 7) + (p4 << 6) + (p3 << 5) + (p2 << 4) + (p1 << 2) + p) as i32;

    let (week, tow_full) = tof_ref.gpst2utc().time2gpst();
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
    Some(geph)
}

/// fidelity: decode_glostr_utc — string 5 UTC parameters (tau_C/tau_GPS)
pub fn decode_glostr_utc(buff: &[u8]) -> Option<[f64; 8]> {
    let mut utc = [0.0f64; 8];
    let mut i = 1 + 80 * 4; /* string 5 */
    if getbitu(buff, i, 4) != 5 {
        return None;
    }
    i += 4 + 11;
    let tau_c = {
        let bits = getbitu(buff, i, 32);
        /* getbits sign extension for 32 bits is identity on u32-as-i32 */
        (bits as i32) as f64 * P2_31
    };
    i += 32 + 1 + 6;
    let tau_gps = {
        let bits = getbitu(buff, i, 22);
        let v = if (bits >> 21) & 1 != 0 {
            (bits as i32) - (1i32 << 22)
        } else {
            bits as i32
        };
        v as f64 * P2_30
    };
    utc[0] = tau_c;
    utc[1] = tau_gps;
    Some(utc)
}

/// fidelity: decode_glostr — ephemeris + UTC parameters from the assembled
/// string buffer; either output may be skipped by the caller.
pub fn decode_glostr(buff: &[u8], tof_ref: Gtime) -> Option<(Geph, [f64; 8])> {
    let geph = decode_glostr_eph(buff, tof_ref)?;
    let utc = decode_glostr_utc(buff)?;
    Some((geph, utc))
}
