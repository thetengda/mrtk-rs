//! fidelity: mrtk_rcv_javad.c — JAVAD receiver protocol. corpus-driven port:
//! frame machine + rotate-xor checksum + GE ephemeris decode; further message
//! families land corpus-driven (ledger-tracked)

use crate::sbf::Raw;
use mrtk_core::time::Gtime;

pub const MAXRAWLEN: usize = 16384;
#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;
const SYS_GPS: i32 = 1;

fn is_txt(b: u8) -> bool {
    b.is_ascii_uppercase() || b == b'~' || b == b':'
}
fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

fn u4l(p: &[u8]) -> u32 {
    u32::from_le_bytes(p[..4].try_into().unwrap())
}
fn i2l(p: &[u8]) -> i16 {
    i16::from_le_bytes(p[..2].try_into().unwrap())
}
fn i4l(p: &[u8]) -> i32 {
    i32::from_le_bytes(p[..4].try_into().unwrap())
}
fn r4l(p: &[u8]) -> f32 {
    f32::from_le_bytes(p[..4].try_into().unwrap())
}
fn r8l(p: &[u8]) -> f64 {
    f64::from_le_bytes(p[..8].try_into().unwrap())
}

/// fidelity: sync_javad — {\r|\n}IIHHH with alpha id and hex length
fn sync_javad(win: &mut [u8; 5], data: u8) -> bool {
    let p = win[0];
    win[0] = win[1];
    win[1] = win[2];
    win[2] = win[3];
    win[3] = win[4];
    win[4] = data;
    (p == b'\r' || p == b'\n')
        && is_txt(win[0])
        && is_txt(win[1])
        && is_hex(win[2])
        && is_hex(win[3])
        && is_hex(win[4])
}

/// fidelity: decodelen — 3 hex digits
fn decodelen(buff: &[u8]) -> usize {
    if !is_hex(buff[0]) || !is_hex(buff[1]) || !is_hex(buff[2]) {
        return 0;
    }
    let s = std::str::from_utf8(&buff[..3]).unwrap_or("");
    usize::from_str_radix(s, 16).unwrap_or(0)
}

/// fidelity: checksum — rotate-left-by-2 xor chain
fn checksum(buff: &[u8], len: usize) -> bool {
    let mut cs = 0u8;
    for b in buff.iter().take(len - 1) {
        cs = cs.rotate_left(2) ^ b;
    }
    cs = cs.rotate_left(2);
    cs == buff[len - 1]
}

/// fidelity: decode_eph GPS lane — floating-point ephemeris record
#[allow(clippy::field_reassign_with_default)]
fn decode_eph_gps(raw: &mut Raw) -> i32 {
    let mut p = 5usize;
    let b = raw.buff;
    if raw.len < 120 {
        return -1;
    }
    let prn = b[p] as i32;
    p += 1;
    let tow = u4l(&b[p..]) as i32;
    p += 4;
    let flag = b[p] as i32;
    p += 1;
    let mut eph = mrtk_nav::eph::Eph::default();
    eph.iodc = i2l(&b[p..]) as i32;
    p += 2;
    let toc = i4l(&b[p..]) as f64;
    p += 4;
    eph.sva = b[p] as i8 as i32;
    p += 1;
    eph.svh = b[p] as i32;
    p += 1;
    let week = i2l(&b[p..]) as i32;
    p += 2;
    eph.tgd[0] = r4l(&b[p..]) as f64;
    p += 4;
    eph.f2 = r4l(&b[p..]) as f64;
    p += 4;
    eph.f1 = r4l(&b[p..]) as f64;
    p += 4;
    eph.f0 = r4l(&b[p..]) as f64;
    p += 4;
    eph.toes = i4l(&b[p..]) as f64;
    p += 4;
    eph.iode = i2l(&b[p..]) as i32;
    p += 2;
    let sqrta = r8l(&b[p..]);
    p += 8;
    eph.e = r8l(&b[p..]);
    p += 8;
    eph.m0 = r8l(&b[p..]) * SC2RAD;
    p += 8;
    eph.omg0 = r8l(&b[p..]) * SC2RAD;
    p += 8;
    eph.i0 = r8l(&b[p..]) * SC2RAD;
    p += 8;
    eph.omg = r8l(&b[p..]) * SC2RAD;
    p += 8;
    eph.deln = r4l(&b[p..]) as f64 * SC2RAD;
    p += 4;
    eph.omgd = r4l(&b[p..]) as f64 * SC2RAD;
    p += 4;
    eph.idot = r4l(&b[p..]) as f64 * SC2RAD;
    p += 4;
    eph.crc = r4l(&b[p..]) as f64;
    p += 4;
    eph.crs = r4l(&b[p..]) as f64;
    p += 4;
    eph.cuc = r4l(&b[p..]) as f64;
    p += 4;
    eph.cus = r4l(&b[p..]) as f64;
    p += 4;
    eph.cic = r4l(&b[p..]) as f64;
    p += 4;
    eph.cis = r4l(&b[p..]) as f64;
    eph.a = sqrta * sqrta;
    if !(1..=32).contains(&prn) {
        return -1;
    }
    let sat = prn;
    eph.type_ = 0;
    eph.flag = (flag >> 1) & 1;
    eph.code = (flag >> 2) & 3;
    eph.fit = (flag & 1) as f64;
    eph.week = week;
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    let tt = if raw.time.sec == 0 {
        0.0
    } else {
        eph.toe.timediff(&raw.time)
    };
    if tt < -302400.0 {
        eph.week += 1;
    } else if tt > 302400.0 {
        eph.week -= 1;
    }
    eph.toe = Gtime::gpst(eph.week, eph.toes);
    eph.toc = Gtime::gpst(eph.week, toc);
    eph.ttr = eph.toe;
    eph.sat = sat;
    if raw.nav_eph.len() < sat as usize {
        raw.nav_eph
            .resize(sat as usize, mrtk_nav::eph::Eph::default());
    }
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_eph[(sat - 1) as usize].iode {
        return 0;
    }
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    let _ = SYS_GPS;
    let _ = tow;
    2
}

/// fidelity: decode_javad — two-character family dispatch
pub fn decode_javad(raw: &mut Raw) -> i32 {
    let id = [raw.buff[0], raw.buff[1]];
    if &id == b"GE" {
        if !checksum(&raw.buff, raw.len) {
            return -1;
        }
        if raw.len < 128 {
            return -1;
        }
        return decode_eph_gps(raw);
    }
    0
}

/// fidelity: input_javad — sync + hex length frame machine
pub fn input_javad(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        let mut win = [
            raw.buff[0],
            raw.buff[1],
            raw.buff[2],
            raw.buff[3],
            raw.buff[4],
        ];
        let hit = sync_javad(&mut win, data);
        raw.buff[..5].copy_from_slice(&win);
        if !hit {
            return 0;
        }
        let len = decodelen(&raw.buff[2..]);
        if len == 0 || len > MAXRAWLEN - 5 {
            raw.buff.iter_mut().for_each(|b| *b = 0);
            return -1;
        }
        raw.len = len + 5;
        raw.nbyte = 5;
        return 0;
    }
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte < raw.len {
        return 0;
    }
    raw.nbyte = 0;
    decode_javad(raw)
}
