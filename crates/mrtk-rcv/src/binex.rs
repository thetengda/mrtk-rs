//! fidelity: mrtk_rcv_binex.c — BINEX stream lane. corpus-driven port: frame
//! machine (sync/variable length/xor-or-crc16 parity) + record 0x01 subrecord
//! 0x01 GPS ephemeris; further records land corpus-driven (ledger-tracked)

use crate::sbf::Raw;
use mrtk_core::time::Gtime;

const SC2RAD: f64 = std::f64::consts::PI;

fn u1(p: &[u8]) -> u32 {
    p[0] as u32
}
fn u2b(p: &[u8]) -> u16 {
    u16::from_be_bytes([p[0], p[1]])
}
fn i4b(p: &[u8]) -> i32 {
    i32::from_be_bytes([p[0], p[1], p[2], p[3]])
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
    let mut crc = 0u16;
    for &b in buff {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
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
    eph.ttr = eph.toe;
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
    let _ = tow;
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
            if body >= raw.buff.len() {
                return -1;
            }
            let sub = raw.buff[body];
            if sub == 0x01 {
                let data = raw.buff[body + 1..].to_vec();
                return decode_bnx_01_01(raw, &data, len as usize - 1);
            }
            0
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
