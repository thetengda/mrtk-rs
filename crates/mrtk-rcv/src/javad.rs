//! fidelity: mrtk_rcv_javad.c — JAVAD receiver protocol. Current slice:
//! upstream byte-class frame machine, receiver date/time priming, explicit ephemeris lanes,
//! GPS UTC and ionosphere. Measurement families remain corpus-driven gaps.

use crate::sbf::Raw;
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_rtcm::ephdec::{adjgpsweek, timeget};
use mrtk_rtcm::msm::{satno_of, SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_IRN, SYS_QZS, SYS_SBS};

pub const MAXRAWLEN: usize = 16384;
#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;

/// fidelity: JAVAD receiver-private time/measurement state. Measurement
/// arrays are added with the measurement-family slice.
#[derive(Clone)]
pub struct JavadState {
    pub tod: i32,
    pub tbase: i32,
}
impl Default for JavadState {
    fn default() -> Self {
        Self { tod: -1, tbase: 0 }
    }
}

fn is_txt(b: u8) -> bool {
    (b'0'..=b'~').contains(&b)
}
fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}
fn u1l(p: &[u8]) -> u8 {
    p[0]
}
fn i1l(p: &[u8]) -> i32 {
    p[0] as i8 as i32
}
fn u2l(p: &[u8]) -> u32 {
    u16::from_le_bytes(p[..2].try_into().unwrap()) as u32
}
fn i2l(p: &[u8]) -> i32 {
    i16::from_le_bytes(p[..2].try_into().unwrap()) as i32
}
fn u4l(p: &[u8]) -> u32 {
    u32::from_le_bytes(p[..4].try_into().unwrap())
}
fn i4l(p: &[u8]) -> i32 {
    i32::from_le_bytes(p[..4].try_into().unwrap())
}
fn r4l(p: &[u8]) -> f32 {
    if u4l(p) == 0x7fc0_0000 {
        return 0.0;
    }
    f32::from_le_bytes(p[..4].try_into().unwrap())
}
fn r8l(p: &[u8]) -> f64 {
    if u4l(&p[4..]) == 0x7ff8_0000 && u4l(p) == 0 {
        return 0.0;
    }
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
fn adjweek(time: Gtime, mut tow: f64) -> Gtime {
    let (week, tow_p) = time.time2gpst();
    if tow < tow_p - 302400.0 {
        tow += 604800.0;
    } else if tow > tow_p + 302400.0 {
        tow -= 604800.0;
    }
    Gtime::gpst(week, tow)
}
fn adjday(time: Gtime, mut tod: f64) -> Gtime {
    let mut ep = time.epoch();
    let tod_p = ep[3] * 3600.0 + ep[4] * 60.0 + ep[5];
    if tod < tod_p - 43200.0 {
        tod += 86400.0;
    } else if tod > tod_p + 43200.0 {
        tod -= 86400.0;
    }
    ep[3] = 0.0;
    ep[4] = 0.0;
    ep[5] = 0.0;
    epoch2time(&ep).timeadd(tod)
}

/// fidelity: decode_RT — receiver time-of-day priming. The observation flush
/// itself is part of the later measurement slice, so an empty buffer is ret0.
fn decode_rt(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) || raw.len < 10 {
        return -1;
    }
    raw.javad.tod = u4l(&raw.buff[5..]) as i32;
    if raw.time.sec == 0 {
        return 0;
    }
    let mut time = raw.time;
    if raw.javad.tbase >= 1 {
        time = time.gpst2utc();
    }
    time = adjday(time, raw.javad.tod as f64 * 0.001);
    if raw.javad.tbase >= 1 {
        time = time.utc2gpst();
    }
    raw.time = time;
    0
}

/// fidelity: decode_RD — date combines with preceding RT time-of-day
fn decode_rd(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) || raw.len < 11 {
        return -1;
    }
    let mut ep = [0.0; 6];
    ep[0] = u2l(&raw.buff[5..]) as f64;
    ep[1] = u1l(&raw.buff[7..]) as f64;
    ep[2] = u1l(&raw.buff[8..]) as f64;
    raw.javad.tbase = u1l(&raw.buff[9..]) as i32;
    if raw.javad.tod < 0 {
        return 0;
    }
    raw.time = epoch2time(&ep).timeadd(raw.javad.tod as f64 * 0.001);
    if raw.javad.tbase >= 1 {
        raw.time = raw.time.utc2gpst();
    }
    0
}

/// fidelity: decode_eph — shared GPS/QZSS/Galileo/BDS/IRN floating-point record
fn decode_eph(raw: &mut Raw, sys: i32) -> i32 {
    let b = raw.buff;
    let mut p = 5usize;
    let prn = u1l(&b[p..]) as i32;
    p += 1;
    let tow = u4l(&b[p..]) as f64;
    p += 4;
    let flag = u1l(&b[p..]) as i32;
    p += 1;
    let mut eph = mrtk_nav::eph::Eph {
        iodc: i2l(&b[p..]),
        ..Default::default()
    };
    p += 2;
    let toc = i4l(&b[p..]) as f64;
    p += 4;
    eph.sva = i1l(&b[p..]);
    p += 1;
    eph.svh = u1l(&b[p..]) as i32;
    p += 1;
    let week = i2l(&b[p..]);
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
    eph.iode = i2l(&b[p..]);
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
    p += 4;
    eph.a = sqrta * sqrta;
    let mut set = 0usize;
    let sat;
    if sys == SYS_GPS || sys == SYS_QZS || sys == SYS_IRN {
        sat = satno_of(sys, prn);
        if sat == 0 {
            return -1;
        }
        eph.type_ = 0;
        eph.flag = (flag >> 1) & 1;
        eph.code = (flag >> 2) & 3;
        eph.fit = (flag & 1) as f64;
        eph.week = adjgpsweek(week, timeget());
        eph.toe = Gtime::gpst(eph.week, eph.toes);
        let tt = eph.toe.timediff(&raw.time);
        if tt < -302400.0 {
            eph.week += 1;
        } else if tt > 302400.0 {
            eph.week -= 1;
        }
        eph.toe = Gtime::gpst(eph.week, eph.toes);
        eph.toc = Gtime::gpst(eph.week, toc);
        eph.ttr = adjweek(eph.toe, tow);
    } else if sys == SYS_GAL {
        sat = satno_of(sys, prn);
        if sat == 0 {
            return -1;
        }
        eph.tgd[0] = r4l(&b[p..]) as f64;
        p += 4;
        eph.tgd[1] = r4l(&b[p..]) as f64;
        p += 4 + 13;
        let navtype = u1l(&b[p..]);
        set = if navtype == 1 { 1 } else { 0 };
        let mut eph_sel = 3;
        if raw.opt.contains("-GALINAV") {
            eph_sel = 1;
        }
        if raw.opt.contains("-GALFNAV") {
            eph_sel = 2;
        }
        if eph_sel & 1 == 0 && set == 0 {
            return 0;
        }
        if eph_sel & 2 == 0 && set == 1 {
            return 0;
        }
        eph.code = if set != 0 {
            (1 << 1) + (1 << 8)
        } else {
            (1 << 0) + (1 << 2) + (1 << 9)
        };
        eph.type_ = set as i32;
        eph.week = week + 1024;
        eph.toe = Gtime::gpst(eph.week, eph.toes);
        let tt = eph.toe.timediff(&raw.time);
        if tt < -302400.0 {
            eph.week += 1;
        } else if tt > 302400.0 {
            eph.week -= 1;
        }
        eph.toe = Gtime::gpst(eph.week, eph.toes);
        eph.toc = Gtime::gpst(eph.week, toc);
        eph.ttr = adjweek(eph.toe, tow);
    } else if sys == SYS_CMP {
        sat = satno_of(sys, prn);
        if sat == 0 {
            return -1;
        }
        eph.type_ = if (6..=58).contains(&prn) { 0 } else { 1 };
        eph.tgd[1] = r4l(&b[p..]) as f64;
        p += 4;
        let sigtype = u1l(&b[p..]);
        eph.code = match sigtype {
            0 => 1,
            1 => 3,
            2 => 5,
            _ => 0,
        };
        eph.week = week;
        eph.toe = Gtime::bdt(week, eph.toes).bdt2gpst();
        eph.toc = Gtime::bdt(week, toc).bdt2gpst();
        eph.ttr = adjweek(eph.toe, tow);
    } else {
        return 0;
    }
    let dedup = (sat - 1) as usize + set * mrtk_rtcm::msm::MAXSAT;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[dedup].toe.timediff(&eph.toe) == 0.0
        && raw.nav_eph[dedup].iode == eph.iode
        && raw.nav_eph[dedup].iodc == eph.iodc
    {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = set as i32;
    2
}

/// fidelity: decode_NE — GLONASS floating-point ephemeris
fn decode_ne(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) {
        return -1;
    }
    if raw.len < 85 {
        return -1;
    }
    let b = raw.buff;
    let mut p = 5usize;
    let prn = u1l(&b[p..]) as i32;
    p += 1;
    let mut geph = mrtk_nav::eph::Geph {
        frq: i1l(&b[p..]),
        ..Default::default()
    };
    p += 1 + 2;
    let tk = i4l(&b[p..]);
    p += 4;
    let tb = i4l(&b[p..]);
    p += 4;
    geph.svh = u1l(&b[p..]) as i32 & 1;
    p += 1;
    geph.age = u1l(&b[p..]) as i32;
    p += 1 + 1;
    for i in 0..3 {
        geph.pos[i] = r8l(&b[p..]) * 1e3;
        p += 8;
    }
    for i in 0..3 {
        geph.vel[i] = r4l(&b[p..]) as f64 * 1e3;
        p += 4;
    }
    for i in 0..3 {
        geph.acc[i] = r4l(&b[p..]) as f64 * 1e3;
        p += 4;
    }
    p += 8;
    geph.taun = r4l(&b[p..]) as f64;
    p += 4;
    geph.gamn = r4l(&b[p..]) as f64;
    p += 4;
    if raw.len >= 93 {
        geph.dtaun = r4l(&b[p..]) as f64;
        geph.sva = u1l(&b[p + 4..]) as i32;
    }
    geph.sat = satno_of(SYS_GLO, prn);
    if geph.sat == 0 || raw.time.sec == 0 {
        return 0;
    }
    geph.iode = (tb / 900) & 0x7f;
    geph.toe = adjday(raw.time, tb as f64 - 10800.0).utc2gpst();
    geph.tof = adjday(raw.time, tk as f64 - 10800.0).utc2gpst();
    if raw.time.timediff(&geph.toe).abs() > 3600.0 {
        return 0;
    }
    let old = raw.nav_geph[(prn - 1) as usize];
    if old.toe.sec != 0 && geph.frq != old.frq {
        return -1;
    }
    if !raw.opt.contains("-EPHALL")
        && geph.toe.timediff(&old.toe).abs() < 1.0
        && geph.svh == old.svh
    {
        return 0;
    }
    raw.nav_geph[(prn - 1) as usize] = geph;
    raw.ephsat = geph.sat;
    2
}

/// fidelity: decode_WE — SBAS ephemeris
fn decode_we(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) || raw.len < 44 {
        return -1;
    }
    let b = raw.buff;
    let mut p = 5usize;
    let prn = u1l(&b[p..]) as i32;
    p += 1 + 1 + 1;
    let mut seph = mrtk_nav::eph::Seph {
        sva: u1l(&b[p..]) as i32,
        ..Default::default()
    };
    p += 1;
    let tod = u4l(&b[p..]) as f64;
    p += 4;
    for i in 0..3 {
        seph.pos[i] = r8l(&b[p..]);
        p += 8;
    }
    for i in 0..3 {
        seph.vel[i] = r4l(&b[p..]) as f64;
        p += 4;
    }
    for i in 0..3 {
        seph.acc[i] = r4l(&b[p..]) as f64;
        p += 4;
    }
    seph.af0 = r4l(&b[p..]) as f64;
    p += 4;
    seph.af1 = r4l(&b[p..]) as f64;
    p += 4;
    let tow = u4l(&b[p..]) as f64;
    p += 4;
    let week = u2l(&b[p..]) as i32;
    seph.sat = satno_of(SYS_SBS, prn);
    if seph.sat == 0 {
        return -1;
    }
    seph.tof = Gtime::gpst(adjgpsweek(week, timeget()), tow);
    seph.t0 = adjday(seph.tof, tod);
    let idx = (prn - 120) as usize;
    if !raw.opt.contains("-EPHALL")
        && seph.t0.timediff(&raw.nav_seph[idx].t0).abs() < 1.0
        && seph.sva == raw.nav_seph[idx].sva
    {
        return 0;
    }
    raw.nav_seph[idx] = seph;
    raw.ephsat = seph.sat;
    2
}

/// fidelity: decode_UO — GPS UTC parameters
fn decode_uo(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) || raw.len < 29 {
        return -1;
    }
    let mut p = 5usize;
    raw.utc_gps[0] = r8l(&raw.buff[p..]);
    p += 8;
    raw.utc_gps[1] = r4l(&raw.buff[p..]) as f64;
    p += 4;
    raw.utc_gps[2] = u4l(&raw.buff[p..]) as f64;
    p += 4;
    raw.utc_gps[3] = adjgpsweek(u2l(&raw.buff[p..]) as i32, timeget()) as f64;
    p += 2;
    raw.utc_gps[4] = i1l(&raw.buff[p..]) as f64;
    9
}

/// fidelity: decode_IO — GPS ionosphere parameters after six skipped bytes
fn decode_io(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) || raw.len < 44 {
        return -1;
    }
    let mut p = 5 + 4 + 2;
    for i in 0..8 {
        raw.ion_gps[i] = r4l(&raw.buff[p..]) as f64;
        p += 4;
    }
    9
}

fn checked_eph(raw: &mut Raw, sys: i32, min_len: usize) -> i32 {
    if !checksum(&raw.buff, raw.len) || raw.len < min_len {
        -1
    } else {
        decode_eph(raw, sys)
    }
}

/// fidelity: decode_javad — two-character family dispatch. Upstream almanac
/// and non-GPS UTC families are explicit unsupported ret0 stubs.
pub fn decode_javad(raw: &mut Raw) -> i32 {
    let id = [raw.buff[0], raw.buff[1]];
    match &id {
        b"~~" => decode_rt(raw),
        b"RD" => decode_rd(raw),
        b"GA" | b"NA" | b"EA" | b"WA" | b"QA" | b"CA" | b"IA" | b"NU" | b"EU" | b"WU" | b"QU" => 0,
        b"GE" => checked_eph(raw, SYS_GPS, 128),
        b"NE" => decode_ne(raw),
        b"EN" => checked_eph(raw, SYS_GAL, 150),
        b"WE" => decode_we(raw),
        b"QE" => checked_eph(raw, SYS_QZS, 128),
        b"CN" => checked_eph(raw, SYS_CMP, 133),
        b"IE" => checked_eph(raw, SYS_IRN, 129),
        b"UO" => decode_uo(raw),
        b"IO" => decode_io(raw),
        _ => 0,
    }
}

fn clearbuff(raw: &mut Raw) {
    raw.buff[..5].fill(0);
    raw.len = 0;
    raw.nbyte = 0;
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
            clearbuff(raw);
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
    let stat = decode_javad(raw);
    clearbuff(raw);
    stat
}
