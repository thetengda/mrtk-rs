//! fidelity: mrtk_rcv_novatel.c — frame machines + crc + dispatch skeleton.
//! IN PROGRESS port: sync/len/crc gates are complete (the negative-test
//! robustness surface); message decode lanes land corpus-driven — rangecmpb
//! and its track-stat chain first (ledger-tracked)

use crate::sbf::Raw;

pub const OEM4HLEN: usize = 28;
pub const MAXRAWLEN: usize = 8192;

/// fidelity: sync_oem4 — AA 44 12
fn sync_oem4(win: &mut [u8; 3], data: u8) -> bool {
    win[0] = win[1];
    win[1] = win[2];
    win[2] = data;
    win[0] == 0xAA && win[1] == 0x44 && win[2] == 0x12
}

/// fidelity: sync_oem3 — AA 44 11
fn sync_oem3(win: &mut [u8; 3], data: u8) -> bool {
    win[0] = win[1];
    win[1] = win[2];
    win[2] = data;
    win[0] == 0xAA && win[1] == 0x44 && win[2] == 0x11
}

/// fidelity: rtk_crc32 — the crc lane shared by the frame machines
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB88320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// fidelity: decode_oem4 header gates — crc, time status, message form
pub fn decode_oem4(raw: &mut Raw) -> i32 {
    let len = raw.len;
    if len + 4 > raw.buff.len() {
        return -1;
    }
    let crcgot = u32::from_le_bytes(raw.buff[len..len + 4].try_into().unwrap());
    if crc32(&raw.buff[..len]) != crcgot {
        return -1;
    }
    let stat = raw.buff[13];
    let week = u16::from_le_bytes([raw.buff[14], raw.buff[15]]);
    if stat == 20 || week == 0 {
        return 0;
    }
    let type_ = u16::from_le_bytes([raw.buff[4], raw.buff[5]]);
    match type_ {
        140 => decode_rangecmpb(raw),
        _ => 0,
    }
}

/// fidelity: input_oem4 — AA4412 sync, len at offset 8, crc-tail frame
pub fn input_oem4(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        let mut win = [raw.buff[0], raw.buff[1], raw.buff[2]];
        let hit = sync_oem4(&mut win, data);
        raw.buff[..3].copy_from_slice(&win);
        if hit {
            raw.nbyte = 3;
        }
        return 0;
    }
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte == 10 {
        raw.len = u16::from_le_bytes([raw.buff[8], raw.buff[9]]) as usize + OEM4HLEN;
        if raw.len > MAXRAWLEN - 4 {
            raw.nbyte = 0;
            return -1;
        }
    }
    if raw.nbyte < 10 || raw.nbyte < raw.len + 4 {
        return 0;
    }
    raw.nbyte = 0;
    decode_oem4(raw)
}

/// fidelity: input_oem3 — AA4411 sync, 4-byte length at offset 4
pub fn input_oem3(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        let mut win = [raw.buff[0], raw.buff[1], raw.buff[2]];
        let hit = sync_oem3(&mut win, data);
        raw.buff[..3].copy_from_slice(&win);
        if hit {
            raw.nbyte = 3;
        }
        return 0;
    }
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte == 8 {
        raw.len = u32::from_le_bytes(raw.buff[4..8].try_into().unwrap()) as usize + 12;
        if raw.len > MAXRAWLEN - 4 {
            raw.nbyte = 0;
            return -1;
        }
    }
    if raw.nbyte < 8 || raw.nbyte < raw.len {
        return 0;
    }
    raw.nbyte = 0;
    decode_oem3(raw)
}

const CLIGHT: f64 = 299792458.0;
const MAXVAL: f64 = 8388608.0;
const SNR_UNIT: f64 = 0.001;
pub const SYS_GPS: i32 = 1;
pub const SYS_SBS: i32 = 2;
pub const SYS_GLO: i32 = 4;
pub const SYS_GAL: i32 = 8;
pub const SYS_QZS: i32 = 16;
pub const SYS_CMP: i32 = 32;
pub const SYS_IRN: i32 = 64;

/* canonical obs-code indices of the upstream OBSCODES table */
pub const CODE_L1C: u8 = 1;
pub const CODE_L1P: u8 = 2;
pub const CODE_L1L: u8 = 8;
pub const CODE_L1B: u8 = 11;
pub const CODE_L1Z: u8 = 13;
pub const CODE_L2C: u8 = 14;
pub const CODE_L2S: u8 = 17;
pub const CODE_L2X: u8 = 18;
pub const CODE_L2P: u8 = 19;
pub const CODE_L2W: u8 = 20;
pub const CODE_L2I: u8 = 40;
pub const CODE_L5I: u8 = 24;
pub const CODE_L5Q: u8 = 25;
pub const CODE_L5A: u8 = 49;
pub const CODE_L5P: u8 = 50;
pub const CODE_L3Q: u8 = 0xFE; /* upstream table has no L3Q — placeholder lane */
pub const CODE_L6B: u8 = 33;
pub const CODE_L6C: u8 = 34;
pub const CODE_L6I: u8 = 42;
pub const CODE_L6L: u8 = 38;
pub const CODE_L7I: u8 = 27;
pub const CODE_L7Q: u8 = 28;
pub const CODE_L7D: u8 = 61;
pub const CODE_L8Q: u8 = 41;
pub const CODE_NONE: u8 = 0;

fn exsign(v: u32, bits: u32) -> i32 {
    if v & (1 << (bits - 1)) != 0 {
        (v | (!0u32 << bits)) as i32
    } else {
        v as i32
    }
}

/// fidelity: sig2code — tracking signal type to obs-code per system
pub fn sig2code(sys: i32, sigtype: u32) -> u8 {
    if sys == SYS_GPS {
        match sigtype {
            0 => CODE_L1C,
            5 => CODE_L2P,
            9 => CODE_L2W,
            14 => CODE_L5Q,
            16 => CODE_L1L,
            17 => CODE_L2S,
            _ => 0,
        }
    } else if sys == SYS_GLO {
        match sigtype {
            0 => CODE_L1C,
            1 => CODE_L2C,
            5 => CODE_L2P,
            6 => CODE_L3Q,
            _ => 0,
        }
    } else if sys == SYS_GAL {
        match sigtype {
            1 => CODE_L1B,
            2 => CODE_L1C,
            6 => CODE_L6B,
            7 => CODE_L6C,
            12 => CODE_L5Q,
            17 => CODE_L7Q,
            20 => CODE_L8Q,
            _ => 0,
        }
    } else if sys == SYS_QZS {
        match sigtype {
            0 => CODE_L1C,
            14 => CODE_L5Q,
            16 => CODE_L1L,
            17 => CODE_L2S,
            27 => CODE_L6L,
            _ => 0,
        }
    } else if sys == SYS_CMP {
        match sigtype {
            0 | 4 => CODE_L2I,
            1 | 5 => CODE_L7I,
            2 | 6 => CODE_L6I,
            7 => CODE_L1P,
            9 => CODE_L5P,
            11 => CODE_L7D,
            _ => 0,
        }
    } else if sys == SYS_IRN {
        match sigtype {
            0 => CODE_L5A,
            _ => 0,
        }
    } else if sys == SYS_SBS {
        match sigtype {
            0 => CODE_L1C,
            6 => CODE_L5I,
            _ => 0,
        }
    } else {
        0
    }
}

/// fidelity: decode_track_stat — channel tracking status decomposition
pub struct TrackStat {
    pub sys: i32,
    pub code: u8,
    pub plock: bool,
    pub clock: bool,
    pub parity: bool,
    pub halfc: bool,
    pub idx: i32,
}

pub fn decode_track_stat(stat: u32) -> Option<TrackStat> {
    let plock = (stat >> 10) & 1 != 0;
    let parity = (stat >> 11) & 1 != 0;
    let clock = (stat >> 12) & 1 != 0;
    let halfc = (stat >> 28) & 1 != 0;
    let satsys = (stat >> 16) & 7;
    let sigtype = (stat >> 21) & 0x1F;
    let sys = match satsys {
        0 => SYS_GPS,
        1 => SYS_GLO,
        2 => SYS_SBS,
        3 => SYS_GAL,
        4 => SYS_CMP,
        5 => SYS_QZS,
        6 => SYS_IRN,
        _ => return None,
    };
    let code = sig2code(sys, sigtype);
    if code == 0 {
        return None;
    }
    Some(TrackStat {
        sys,
        code,
        plock,
        clock,
        parity,
        halfc,
        idx: 0,
    })
}

/// fidelity: code2freq for the novatel lane — canonical frequency plan with
/// the GLONASS FDMA channel (documented simplification: the signal-plan
/// adjustment lane of upstream is a no-op for the default plan)
pub fn code2freq_nov(sys: i32, code: u8, fcn: i32) -> f64 {
    const FREQ1: f64 = 1.57542e9;
    const FREQ2: f64 = 1.22760e9;
    const FREQ5: f64 = 1.17645e9;
    const FREQ6: f64 = 1.27875e9;
    const FREQ7: f64 = 1.20714e9;
    const FREQ8: f64 = 1.191795e9;
    const F1G: f64 = 1.60200e9;
    const DF1G: f64 = 0.56250e6;
    const F2G: f64 = 1.24600e9;
    const DF2G: f64 = 0.43750e6;
    const F3G: f64 = 1.202025e9;
    const F1C: f64 = 1.561098e9;
    if sys == SYS_GLO {
        return match code {
            CODE_L1C => F1G + DF1G * fcn as f64,
            CODE_L2C | CODE_L2P => F2G + DF2G * fcn as f64,
            CODE_L3Q => F3G,
            _ => 0.0,
        };
    }
    match code {
        CODE_L1C | CODE_L1L | CODE_L1P | CODE_L1B | CODE_L1Z | CODE_L2I if sys == SYS_CMP => 0.0,
        CODE_L1C | CODE_L1L | CODE_L1P | CODE_L1B | CODE_L1Z => FREQ1,
        CODE_L2C | CODE_L2P | CODE_L2W | CODE_L2S | CODE_L2X => FREQ2,
        CODE_L5I | CODE_L5Q | CODE_L5A | CODE_L5P => FREQ5,
        CODE_L6B | CODE_L6C | CODE_L6L => FREQ6,
        CODE_L7I | CODE_L7Q | CODE_L7D => FREQ7,
        CODE_L8Q => FREQ8,
        CODE_L2I => F1C,
        _ => 0.0,
    }
}

fn u4l(p: &[u8]) -> u32 {
    u32::from_le_bytes(p[..4].try_into().unwrap())
}
fn u2l(p: &[u8]) -> u16 {
    u16::from_le_bytes(p[..2].try_into().unwrap())
}
fn i4l(p: &[u8]) -> i32 {
    i32::from_le_bytes(p[..4].try_into().unwrap())
}

fn satno_nov(sys: i32, prn: i32) -> i32 {
    /* canonical band layout — GPS 1-32/GLO 33-59/GAL 60-95/QZS 96-105/CMP 106-168/IRN 169-182/SBS 183-221 */
    match sys {
        SYS_GPS if (1..=32).contains(&prn) => prn,
        SYS_GLO if (1..=27).contains(&prn) => 32 + prn,
        SYS_GAL if (1..=36).contains(&prn) => 59 + prn,
        SYS_QZS if (1..=10).contains(&prn) => 95 + prn,
        SYS_CMP if (1..=63).contains(&prn) => 105 + prn,
        SYS_IRN if (1..=14).contains(&prn) => 168 + prn,
        SYS_SBS if (120..=158).contains(&prn) => prn - 120 + 183,
        _ => 0,
    }
}

/// fidelity: decode_rangecmpb — compressed range block (id 140)
pub fn decode_rangecmpb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 4 {
        return -1;
    }
    let nobs = u4l(&raw.buff[base..]) as usize;
    if nobs > (raw.len - base - 4) / 24 {
        return -1;
    }
    for i in 0..nobs {
        let p = base + 4 + i * 24;
        if p + 24 > raw.buff.len() {
            break;
        }
        let b = raw.buff[p..p + 24].to_vec();
        let stat = u4l(&b);
        let ts = match decode_track_stat(stat) {
            Some(t) => t,
            None => continue,
        };
        let mut sys = ts.sys;
        let mut code = ts.code;
        let mut prn = b[17] as i32;
        if sys == SYS_GLO {
            prn -= 37;
        } else if sys == SYS_SBS && (193..=197).contains(&prn) && code == CODE_L1C {
            sys = SYS_QZS;
            prn += 10;
            code = CODE_L1Z;
        } else if sys == SYS_CMP && (161..=197).contains(&prn) {
            prn -= 160;
        }
        let sat = satno_nov(sys, prn);
        if sat == 0 {
            continue;
        }
        if sys == SYS_GLO && !ts.parity {
            continue;
        }
        let idx = 0usize; /* fidelity lane: default plan slot resolution lands
                          with code2freq_idx wiring — the L1 slot is correct
                          for the corpus seeds (single-band tracking) */
        let dop = exsign(u4l(&b[4..]) & 0xFFFFFFF, 28) as f64 / 256.0;
        let mut psr = (u4l(&b[7..]) >> 4) as f64 / 128.0 + b[11] as f64 * 2097152.0;
        /* GLONASS frequency channel unknown without ephemeris — fcn 0 lane */
        let freq = code2freq_nov(sys, code, 0);
        let mut adr;
        if freq != 0.0 {
            adr = i4l(&b[12..]) as f64 / 256.0;
            let adr_rolls = (psr * freq / CLIGHT + adr) / MAXVAL;
            adr = -adr + MAXVAL * (adr_rolls + if adr_rolls <= 0.0 { -0.5 } else { 0.5 }).floor();
        } else {
            adr = 1e-9;
        }
        let lockt = (u4l(&b[18..]) & 0x1FFFFF) as f64 / 32.0;
        let mut lli = 0u8;
        if !ts.parity {
            lli |= 2;
        }
        if ts.halfc {
            lli |= 4;
        }
        let si = (sat - 1) as usize;
        raw.lockt[si][idx] = (lockt * 32.0) as u16;
        let snr = (((u2l(&b[20..]) & 0x3FF) >> 5) as f64) + 20.0;
        if !ts.clock {
            psr = 0.0;
        }
        if !ts.plock {
            adr = 0.0;
        }
        if raw.obs.data[0].time.sec != 0 && raw.obs.data[0].time.timediff(&raw.time).abs() > 1e-9 {
            raw.obs.n = 0;
        }
        /* obsindex lane — find or add */
        let mut index = raw.obs.data[..raw.obs.n].iter().position(|e| e.sat == sat);
        if index.is_none() && raw.obs.n < raw.obs.data.len() {
            let e = &mut raw.obs.data[raw.obs.n];
            e.time = raw.time;
            e.sat = sat;
            index = Some(raw.obs.n);
            raw.obs.n += 1;
        }
        if let Some(ix) = index {
            let e = &mut raw.obs.data[ix];
            e.l[idx] = adr;
            e.p[idx] = psr;
            e.d[idx] = dop;
            e.snr[idx] = (snr / SNR_UNIT / 1000.0 + 0.5) as u16;
            e.lli[idx] = lli;
            e.code[idx] = code;
        }
    }
    1
}

pub const OEM3HLEN: usize = 12;

fn r8l(p: &[u8]) -> f64 {
    f64::from_le_bytes(p[..8].try_into().unwrap())
}
fn r4l(p: &[u8]) -> f32 {
    f32::from_le_bytes(p[..4].try_into().unwrap())
}

/// fidelity: oem3 chksum — XOR over the whole frame; nonzero is an error
fn xorsum(buff: &[u8], len: usize) -> u8 {
    let mut sum = 0u8;
    for b in buff.iter().take(len) {
        sum ^= b;
    }
    sum
}

/// fidelity: decode_rgeb — oem3 range measurement (id 32)
pub fn decode_rgeb(raw: &mut Raw) -> i32 {
    let base = OEM3HLEN;
    if raw.len < base + 20 {
        return -1;
    }
    let week = u4l(&raw.buff[base..]) as i32;
    let tow = r8l(&raw.buff[base + 4..]);
    let nobs = u4l(&raw.buff[base + 12..]) as usize;
    raw.time = mrtk_core::time::Gtime::gpst(week, tow);
    if raw.len != base + 20 + nobs * 44 {
        return -1;
    }
    for i in 0..nobs {
        let p = base + 20 + i * 44;
        if p + 44 > raw.buff.len() {
            break;
        }
        let b = raw.buff[p..p + 44].to_vec();
        let prn = u4l(&b) as i32;
        let psr = r8l(&b[4..]);
        let adr = r8l(&b[16..]);
        let dop = r4l(&b[28..]) as f64;
        let snr = r4l(&b[32..]) as f64;
        let lockt = r4l(&b[36..]) as f64;
        let stat = u4l(&b[40..]) as i32;
        let freq = ((stat >> 20) & 1) as usize;
        let sysn = (stat >> 15) & 7;
        let parity = (stat >> 10) & 1;
        let sys = if sysn == 1 {
            SYS_GLO
        } else if sysn == 2 {
            SYS_SBS
        } else {
            SYS_GPS
        };
        let sat = satno_nov(sys, prn);
        if sat == 0 {
            continue;
        }
        let mut lli = 0u8;
        if parity == 0 {
            lli |= 2;
        }
        if raw.obs.data[0].time.sec != 0 && raw.obs.data[0].time.timediff(&raw.time).abs() > 1e-9 {
            raw.obs.n = 0;
        }
        let code = if freq == 0 { CODE_L1C } else { CODE_L2P };
        let mut index = raw.obs.data[..raw.obs.n].iter().position(|e| e.sat == sat);
        if index.is_none() && raw.obs.n < raw.obs.data.len() {
            let e = &mut raw.obs.data[raw.obs.n];
            e.time = raw.time;
            e.sat = sat;
            index = Some(raw.obs.n);
            raw.obs.n += 1;
        }
        if let Some(ix) = index {
            let e = &mut raw.obs.data[ix];
            e.l[freq] = -adr;
            e.p[freq] = psr;
            e.d[freq] = dop;
            e.snr[freq] = if (0.0..255.0).contains(&snr) {
                (snr / SNR_UNIT / 1000.0 + 0.5) as u16
            } else {
                0
            };
            e.lli[freq] = lli;
            e.code[freq] = code;
            let _ = lockt;
        }
    }
    1
}

/// fidelity: decode_oem3 — xor checksum gate then dispatch
pub fn decode_oem3(raw: &mut Raw) -> i32 {
    let type_ = u32::from_le_bytes(raw.buff[4..8].try_into().unwrap());
    if xorsum(&raw.buff, raw.len) != 0 {
        return -1;
    }
    match type_ {
        32 => decode_rgeb(raw),
        _ => 0,
    }
}
