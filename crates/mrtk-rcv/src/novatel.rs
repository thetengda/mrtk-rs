//! fidelity: mrtk_rcv_novatel.c — OEM3/OEM4 frame machines and checksum gates,
//! OEM4 RANGECMPB/RANGE/RAWEPHEM/GPSEPHEM/GLOEPHEMERIS/Galileo-nav/QZSS-nav/IONUTC/SBAS-frame lanes plus
//! the full OEM3 dispatch surface (RGEB/RGED/REPB/FRMB/IONB/UTCB), canonical
//! obs-code indices, signal-plan slot arbitration, and receiver lock-state
//! handling. The upstream OEM4 dispatch surface is now covered.

use crate::sbf::{raw_glol2code, raw_selglol2, Raw};
use mrtk_rtcm::msm::{code2freq_idx_plan, code2freq_plan, NEXOBS, NFREQ};

pub const OEM4HLEN: usize = 28;
pub const MAXRAWLEN: usize = 16384;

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

use mrtk_core::bits::crc32;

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
    let msg = (raw.buff[6] >> 4) & 0x3;
    let stat = raw.buff[13];
    let week = u16::from_le_bytes([raw.buff[14], raw.buff[15]]);
    if stat == 20 || week == 0 {
        return 0;
    }
    let week = mrtk_rtcm::ephdec::adjgpsweek(week as i32, mrtk_rtcm::ephdec::timeget());
    let tow = u32::from_le_bytes(raw.buff[16..20].try_into().unwrap()) as f64 * 0.001;
    raw.time = mrtk_core::time::Gtime::gpst(week, tow);
    if msg != 0 {
        return 0;
    }
    let type_ = u16::from_le_bytes([raw.buff[4], raw.buff[5]]);
    match type_ {
        7 => decode_gpsephemb(raw),
        8 => decode_ionutcb(raw),
        41 => decode_rawephemb(raw),
        43 => decode_rangeb(raw),
        140 => decode_rangecmpb(raw),
        287 | 973 => decode_rawwaasframeb(raw),
        723 => decode_gloephemerisb(raw),
        1121 => decode_galclockb(raw),
        1122 => decode_galephemerisb(raw),
        1127 => decode_galionob(raw),
        1309 => decode_galinavephemerisb(raw),
        1330 => decode_qzssrawsubframeb(raw),
        1331 => decode_qzssrawephemb(raw),
        1336 => decode_qzssephemerisb(raw),
        1347 => decode_qzssionutcb(raw),
        1696 => decode_bdsephemerisb(raw),
        2123 => decode_navicephemerisb(raw),
        _ => 0,
    }
}

/// fidelity: input_oem4f — frame-oriented file input with upstream's
/// 4096-byte sync scan limit and block reads. EOF or a short frame read
/// returns -2.
pub fn input_oem4f<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    if raw.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            let mut win = [raw.buff[0], raw.buff[1], raw.buff[2]];
            let hit = sync_oem4(&mut win, data[0]);
            raw.buff[..3].copy_from_slice(&win);
            if hit {
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    if reader.read_exact(&mut raw.buff[3..10]).is_err() {
        return -2;
    }
    raw.nbyte = 10;
    raw.len = u16::from_le_bytes([raw.buff[8], raw.buff[9]]) as usize + OEM4HLEN;
    if raw.len > MAXRAWLEN - 4 {
        raw.nbyte = 0;
        return -1;
    }
    /* raw.len excludes the four CRC bytes; after ten header bytes upstream
    reads raw.len-6 more bytes, yielding raw.len+4 total frame bytes. */
    if reader.read_exact(&mut raw.buff[10..raw.len + 4]).is_err() {
        return -2;
    }
    raw.nbyte = 0;
    decode_oem4(raw)
}

/// fidelity: input_oem3f — frame-oriented OEM3 file input. Unlike the byte
/// machine, malformed lengths below the 12-byte header attempt an impossible
/// upstream fread and therefore surface as a short read (-2).
pub fn input_oem3f<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    if raw.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            let mut win = [raw.buff[0], raw.buff[1], raw.buff[2]];
            let hit = sync_oem3(&mut win, data[0]);
            raw.buff[..3].copy_from_slice(&win);
            if hit {
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    if reader.read_exact(&mut raw.buff[3..12]).is_err() {
        return -2;
    }
    raw.nbyte = 12;
    raw.len = u32::from_le_bytes(raw.buff[8..12].try_into().unwrap()) as usize;
    if raw.len > MAXRAWLEN {
        raw.nbyte = 0;
        return -1;
    }
    if raw.len < 12 || reader.read_exact(&mut raw.buff[12..raw.len]).is_err() {
        return -2;
    }
    raw.nbyte = 0;
    decode_oem3(raw)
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
    if raw.nbyte == 12 {
        raw.len = u32::from_le_bytes(raw.buff[8..12].try_into().unwrap()) as usize;
        if raw.len > MAXRAWLEN {
            raw.nbyte = 0;
            return -1;
        }
    }
    if raw.nbyte < 12 || raw.nbyte < raw.len {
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
pub const CODE_L2S: u8 = 16;
pub const CODE_L2X: u8 = 18;
pub const CODE_L2P: u8 = 19;
pub const CODE_L2W: u8 = 20;
pub const CODE_L2I: u8 = 40;
pub const CODE_L5I: u8 = 24;
pub const CODE_L5Q: u8 = 25;
pub const CODE_L5A: u8 = 49;
pub const CODE_L5P: u8 = 58;
pub const CODE_L3Q: u8 = 45;
pub const CODE_L6B: u8 = 31;
pub const CODE_L6C: u8 = 32;
pub const CODE_L6I: u8 = 42;
pub const CODE_L6L: u8 = 36;
pub const CODE_L7I: u8 = 27;
pub const CODE_L7Q: u8 = 28;
pub const CODE_L7D: u8 = 61;
pub const CODE_L8Q: u8 = 38;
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

pub fn decode_track_stat(stat: u32, plan: &mrtk_rtcm::msm::SigPlan) -> Option<TrackStat> {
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
    let idx = code2freq_idx_plan(sys, code, plan);
    if idx < 0 {
        return None;
    }
    Some(TrackStat {
        sys,
        code,
        plock,
        clock,
        parity,
        halfc,
        idx,
    })
}

/// fidelity: checkpri — primary/extended slot arbitration for multiple codes
/// of one band. The option arms intentionally mirror upstream's exact spelling
/// and comparisons, including its unusual -GL2S/CODE_L2X arm.
fn checkpri(raw: &Raw, sys: i32, code: u8, idx: i32) -> i32 {
    let nex = NEXOBS as i32;
    let nfreq = NFREQ as i32;
    if sys == SYS_GPS {
        if raw.opt.contains("-GL1L") && idx == 0 {
            return if code == CODE_L1L { 0 } else { -1 };
        }
        if raw.opt.contains("-GL2S") && idx == 1 {
            return if code == CODE_L2X { 1 } else { -1 };
        }
        if raw.opt.contains("-GL2P") && idx == 1 {
            return if code == CODE_L2P { 1 } else { -1 };
        }
        if code == CODE_L1L {
            return if nex < 1 { -1 } else { nfreq };
        }
        if code == CODE_L2S {
            return if nex < 2 { -1 } else { nfreq + 1 };
        }
        if code == CODE_L2P {
            return if nex < 3 { -1 } else { nfreq + 2 };
        }
    } else if sys == SYS_GLO {
        if raw.opt.contains("-RL2C") && idx == 1 && raw_glol2code(raw) == 0 {
            return if code == CODE_L2C { 1 } else { -1 };
        }
        if code == CODE_L2C {
            return if nex < 1 { -1 } else { nfreq };
        }
    } else if sys == SYS_GAL {
        if raw.opt.contains("-EL6B") && idx == 3 {
            return if code == CODE_L6B { 3 } else { -1 };
        }
        if code == CODE_L6B {
            return if nex < 2 { -1 } else { nfreq };
        }
    } else if sys == SYS_QZS {
        if raw.opt.contains("-JL1L") && idx == 0 {
            return if code == CODE_L1L { 0 } else { -1 };
        }
        if raw.opt.contains("-JL1Z") && idx == 0 {
            return if code == CODE_L1Z { 0 } else { -1 };
        }
        if code == CODE_L1L {
            return if nex < 1 { -1 } else { nfreq };
        }
        if code == CODE_L1Z {
            return if nex < 2 { -1 } else { nfreq + 1 };
        }
    } else if sys == SYS_CMP {
        if raw.opt.contains("-CL1P") && idx == 0 {
            return if code == CODE_L1P { 0 } else { -1 };
        }
        if raw.opt.contains("-CL7D") && idx == 0 {
            return if code == CODE_L7D { 0 } else { -1 };
        }
        if code == CODE_L1P {
            return if nex < 1 { -1 } else { nfreq };
        }
        if code == CODE_L7D {
            return if nex < 2 { -1 } else { nfreq + 1 };
        }
    }
    if idx < nfreq {
        idx
    } else {
        -1
    }
}

/// fidelity: sat2freq for the receiver raw lane — GLONASS uses the ephemeris
/// frequency channel first, then raw->nav.glo_fcn; without either there is no
/// carrier frequency and the phase is the upstream 1e-9 sentinel.
fn sat2freq_nov(raw: &Raw, sys: i32, code: u8, prn: i32, sat: i32) -> f64 {
    let mut fcn = 0;
    if sys == SYS_GLO {
        let mut found = None;
        for g in &raw.nav_geph {
            if g.sat == sat {
                found = Some(g.frq);
                break;
            }
        }
        if let Some(frq) = found {
            fcn = frq;
        } else if (1..=27).contains(&prn) && raw.glo_fcn[(prn - 1) as usize] > 0 {
            fcn = raw.glo_fcn[(prn - 1) as usize] as i32 - 8;
        } else {
            return 0.0;
        }
    }
    code2freq_plan(sys, code, fcn, &raw.sigplan)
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
        SYS_QZS if (193..=202).contains(&prn) => prn - 97,
        SYS_CMP if (1..=63).contains(&prn) => 105 + prn,
        SYS_IRN if (1..=14).contains(&prn) => 168 + prn,
        SYS_SBS if (120..=158).contains(&prn) => prn - 120 + 183,
        _ => 0,
    }
}

/// fidelity: decode_rangecmpb — compressed range block (id 140)
pub fn decode_rangecmpb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    let glo_bias = raw
        .opt
        .find("-GLOBIAS=")
        .and_then(|p| {
            raw.opt[p + 9..]
                .split_whitespace()
                .next()?
                .parse::<f64>()
                .ok()
        })
        .unwrap_or(0.0);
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
        let ts = match decode_track_stat(stat, &raw.sigplan) {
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
        let idx = checkpri(raw, sys, code, ts.idx);
        if idx < 0 {
            continue;
        }
        let idx = idx as usize;
        let mut dop = exsign(u4l(&b[4..]) & 0xFFFFFFF, 28) as f64 / 256.0;
        let mut psr = (u4l(&b[7..]) >> 4) as f64 / 128.0 + b[11] as f64 * 2097152.0;
        let freq = sat2freq_nov(raw, sys, code, prn, sat);
        let mut adr;
        if freq != 0.0 {
            adr = i4l(&b[12..]) as f64 / 256.0;
            let adr_rolls = (psr * freq / CLIGHT + adr) / MAXVAL;
            adr = -adr + MAXVAL * (adr_rolls + if adr_rolls <= 0.0 { -0.5 } else { 0.5 }).floor();
            if sys == SYS_GLO {
                adr += glo_bias * freq / CLIGHT;
            }
        } else {
            adr = 1e-9;
        }
        let lockt = (u4l(&b[18..]) & 0x1FFFFF) as f64 / 32.0;
        let si = (sat - 1) as usize;
        let mut lli = 0u8;
        if raw.tobs[si][idx].sec != 0 {
            let tt = raw.time.timediff(&raw.tobs[si][idx]);
            if lockt < 65535.968 && lockt - raw.lockt[si][idx] + 0.05 <= tt {
                lli |= 1; /* LLI_SLIP */
            }
        }
        if !ts.parity {
            lli |= 2; /* LLI_HALFC */
        }
        if ts.halfc {
            lli |= 0x40; /* LLI_HALFA */
        }
        raw.tobs[si][idx] = raw.time;
        raw.lockt[si][idx] = lockt;
        raw.halfc[si][idx] = ts.halfc as u8;
        let snr = (((u2l(&b[20..]) & 0x3FF) >> 5) as f64) + 20.0;
        if !ts.clock {
            psr = 0.0;
        }
        if !ts.plock {
            adr = 0.0;
            dop = 0.0;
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
            e.d[idx] = mrtk_rtcm::msm::obsd_doppler(dop);
            e.snr[idx] = (snr / SNR_UNIT + 0.5) as u16;
            e.lli[idx] = lli;
            e.code[idx] = code;
        }
    }
    raw_selglol2(raw); /* GLONASS L2C/A, else L2P (#665) */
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
    let week =
        mrtk_rtcm::ephdec::adjgpsweek(u4l(&raw.buff[base..]) as i32, mrtk_rtcm::ephdec::timeget());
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
        let si = (sat - 1) as usize;
        let mut lli = 0u8;
        if raw.tobs[si][freq].sec != 0 {
            let tt = raw.time.timediff(&raw.tobs[si][freq]);
            if lockt - raw.lockt[si][freq] + 0.05 < tt || parity as u8 != raw.halfc[si][freq] {
                lli |= 1;
            }
        }
        if parity == 0 {
            lli |= 2;
        }
        raw.tobs[si][freq] = raw.time;
        raw.lockt[si][freq] = lockt;
        raw.halfc[si][freq] = parity as u8;
        if raw.obs.data[0].time.sec != 0 && raw.obs.data[0].time.timediff(&raw.time).abs() > 1e-9 {
            raw.obs.n = 0;
        }
        let code = if freq == 0 { CODE_L1C } else { CODE_L2P };
        let f = code2freq_idx_plan(sys, code, &raw.sigplan);
        let mut index = raw.obs.data[..raw.obs.n].iter().position(|e| e.sat == sat);
        if index.is_none() && raw.obs.n < raw.obs.data.len() {
            let e = &mut raw.obs.data[raw.obs.n];
            e.time = raw.time;
            e.sat = sat;
            index = Some(raw.obs.n);
            raw.obs.n += 1;
        }
        if let (Some(ix), true) = (index, f >= 0) {
            let slot = f as usize;
            let e = &mut raw.obs.data[ix];
            e.l[slot] = -adr;
            e.p[slot] = psr;
            e.d[slot] = mrtk_rtcm::msm::obsd_doppler(dop);
            e.snr[slot] = if (0.0..255.0).contains(&snr) {
                (snr / SNR_UNIT + 0.5) as u16
            } else {
                0
            };
            e.lli[slot] = lli;
            e.code[slot] = code;
        }
    }
    1
}

/// fidelity: decode_rged — OEM3 compressed range measurement (id 65)
pub fn decode_rged(raw: &mut Raw) -> i32 {
    const WL1: f64 = 0.1902936727984;
    const WL2: f64 = 0.2442102134246;
    let base = OEM3HLEN;
    if raw.len < base + 12 {
        return -1;
    }
    let nobs = u16::from_le_bytes([raw.buff[base], raw.buff[base + 1]]) as usize;
    let week = mrtk_rtcm::ephdec::adjgpsweek(
        u16::from_le_bytes([raw.buff[base + 2], raw.buff[base + 3]]) as i32,
        mrtk_rtcm::ephdec::timeget(),
    );
    let tow = u4l(&raw.buff[base + 4..]) as f64 / 100.0;
    raw.time = mrtk_core::time::Gtime::gpst(week, tow);
    if raw.len != base + 12 + nobs * 20 {
        return -1;
    }
    for i in 0..nobs {
        let p = base + 12 + i * 20;
        let b = raw.buff[p..p + 20].to_vec();
        let word = u4l(&b);
        let prn = (word & 0x3F) as i32;
        let snr = (((word >> 6) & 0x1F) + 20) as f64;
        let lockt = (word >> 11) as f64 / 32.0;
        let mut adr = -(i4l(&b[4..]) as f64) / 256.0;
        let word = u4l(&b[8..]);
        let psrh = (word & 0xF) as f64;
        let dop = exsign(word >> 4, 28) as f64 / 256.0;
        let psrl = u4l(&b[12..]) as f64;
        let stat = u4l(&b[16..]) >> 8;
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
        let psr = (psrh * 4294967296.0 + psrl) / 128.0;
        let adr_rolls = ((psr / if freq == 0 { WL1 } else { WL2 } - adr) / MAXVAL + 0.5).floor();
        adr += MAXVAL * adr_rolls;

        let si = (sat - 1) as usize;
        let mut lli = 0u8;
        if raw.tobs[si][freq].sec != 0 {
            let tt = raw.time.timediff(&raw.tobs[si][freq]);
            if lockt - raw.lockt[si][freq] + 0.05 < tt || parity as u8 != raw.halfc[si][freq] {
                lli |= 1;
            }
        }
        if parity == 0 {
            lli |= 2;
        }
        raw.tobs[si][freq] = raw.time;
        raw.lockt[si][freq] = lockt;
        raw.halfc[si][freq] = parity as u8;

        if raw.obs.data[0].time.sec != 0 && raw.obs.data[0].time.timediff(&raw.time).abs() > 1e-9 {
            raw.obs.n = 0;
        }
        let code = if freq == 0 { CODE_L1C } else { CODE_L2P };
        let f = code2freq_idx_plan(sys, code, &raw.sigplan);
        let mut index = raw.obs.data[..raw.obs.n].iter().position(|e| e.sat == sat);
        if index.is_none() && raw.obs.n < raw.obs.data.len() {
            let e = &mut raw.obs.data[raw.obs.n];
            e.time = raw.time;
            e.sat = sat;
            index = Some(raw.obs.n);
            raw.obs.n += 1;
        }
        if let (Some(ix), true) = (index, f >= 0) {
            let slot = f as usize;
            let e = &mut raw.obs.data[ix];
            e.l[slot] = adr;
            e.p[slot] = psr;
            e.d[slot] = mrtk_rtcm::msm::obsd_doppler(dop);
            e.snr[slot] = (snr / SNR_UNIT + 0.5) as u16;
            e.lli[slot] = lli;
            e.code[slot] = code;
        }
    }
    1
}

/// fidelity: decode_repb — OEM3 GPS raw ephemeris (id 14)
pub fn decode_repb(raw: &mut Raw) -> i32 {
    let base = OEM3HLEN;
    if raw.len != base + 96 {
        return -1;
    }
    let prn = u4l(&raw.buff[base..]) as i32;
    let sat = satno_nov(SYS_GPS, prn);
    if sat == 0 {
        return -1;
    }
    let frame_end = (base + 4 + 90).min(raw.buff.len());
    let Some(mut eph) = mrtk_nav::lnav::decode_frame_eph(&raw.buff[base + 4..frame_end], |week| {
        mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
    }) else {
        return -1;
    };
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_eph[idx].iode {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_frmb — OEM3 framed SBAS navigation data (id 54)
pub fn decode_frmb(raw: &mut Raw) -> i32 {
    let base = OEM3HLEN;
    if raw.len < base + 53 {
        return -1;
    }
    let week =
        mrtk_rtcm::ephdec::adjgpsweek(u4l(&raw.buff[base..]) as i32, mrtk_rtcm::ephdec::timeget());
    let tow = r8l(&raw.buff[base + 4..]);
    let prn = u4l(&raw.buff[base + 12..]) as i32;
    let nbit = u4l(&raw.buff[base + 20..]) as i32;
    raw.time = mrtk_core::time::Gtime::gpst(week, tow);
    if nbit != 250 {
        return 0;
    }
    if !(120..=158).contains(&prn) {
        return -1;
    }
    raw.sbs_week = week;
    raw.sbs_tow = tow as i32;
    raw.sbs_prn = prn;
    raw.sbs_band = 0;
    raw.sbs_msg[..29].copy_from_slice(&raw.buff[base + 24..base + 53]);
    3
}

/// fidelity: decode_ionb — OEM3 GPS ionosphere parameters (id 16)
pub fn decode_ionb(raw: &mut Raw) -> i32 {
    let base = OEM3HLEN;
    if raw.len != base + 64 {
        return -1;
    }
    for i in 0..8 {
        raw.ion_gps[i] = r8l(&raw.buff[base + i * 8..]);
    }
    9
}

/// fidelity: decode_utcb — OEM3 GPS UTC parameters (id 17)
pub fn decode_utcb(raw: &mut Raw) -> i32 {
    let base = OEM3HLEN;
    if raw.len != base + 40 {
        return -1;
    }
    raw.utc_gps[0] = r8l(&raw.buff[base..]);
    raw.utc_gps[1] = r8l(&raw.buff[base + 8..]);
    raw.utc_gps[2] = u4l(&raw.buff[base + 16..]) as f64;
    raw.utc_gps[3] = mrtk_rtcm::ephdec::adjgpsweek(
        u4l(&raw.buff[base + 20..]) as i32,
        mrtk_rtcm::ephdec::timeget(),
    ) as f64;
    raw.utc_gps[4] = i4l(&raw.buff[base + 28..]) as f64;
    9
}

/// fidelity: decode_rangeb — OEM4 uncompressed range measurement (id 43)
pub fn decode_rangeb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    let glo_bias = raw
        .opt
        .find("-GLOBIAS=")
        .and_then(|p| {
            raw.opt[p + 9..]
                .split_whitespace()
                .next()?
                .parse::<f64>()
                .ok()
        })
        .unwrap_or(0.0);
    if raw.len < base + 4 {
        return -1;
    }
    let nobs = u4l(&raw.buff[base..]) as usize;
    if nobs > (raw.len - base - 4) / 44 {
        return -1;
    }
    for i in 0..nobs {
        let p = base + 4 + i * 44;
        let b = raw.buff[p..p + 44].to_vec();
        let Some(ts) = decode_track_stat(u4l(&b[40..]), &raw.sigplan) else {
            continue;
        };
        let sys0 = ts.sys;
        let mut sys = sys0;
        let mut code = ts.code;
        let mut prn = u2l(&b) as i32;
        if sys == SYS_GLO {
            prn -= 37;
        } else if sys == SYS_SBS && (183..=191).contains(&prn) && code == CODE_L1C {
            sys = SYS_QZS;
            prn += 10;
            code = CODE_L1Z;
        } else if sys == SYS_CMP && (161..=197).contains(&prn) {
            prn -= 160;
        }
        let sat = satno_nov(sys, prn);
        if sat == 0 || (sys == SYS_GLO && !ts.parity) {
            continue;
        }
        let idx = checkpri(raw, sys, code, ts.idx);
        if idx < 0 {
            continue;
        }
        let idx = idx as usize;
        let gfrq = u2l(&b[2..]) as u8;
        let mut psr = r8l(&b[4..]);
        let mut adr = r8l(&b[16..]);
        let mut dop = r4l(&b[28..]) as f64;
        let snr = r4l(&b[32..]) as f64;
        let lockt = r4l(&b[36..]) as f64;

        if sys == SYS_GLO {
            let freq = sat2freq_nov(raw, sys, code, prn, sat);
            adr -= glo_bias * freq / CLIGHT;
            let fi = (prn - 1) as usize;
            if raw.glo_fcn[fi] == 0 {
                raw.glo_fcn[fi] = gfrq;
            }
        }

        let si = (sat - 1) as usize;
        let mut lli = 0u8;
        if raw.tobs[si][idx].sec != 0 {
            let tt = raw.time.timediff(&raw.tobs[si][idx]);
            if lockt - raw.lockt[si][idx] + 0.05 <= tt {
                lli |= 1;
            }
        }
        if !ts.parity {
            lli |= 2;
        }
        if ts.halfc {
            lli |= 0x40;
        }
        raw.tobs[si][idx] = raw.time;
        raw.lockt[si][idx] = lockt;
        raw.halfc[si][idx] = ts.halfc as u8;

        if !ts.clock {
            psr = 0.0;
        }
        if !ts.plock {
            adr = 0.0;
            dop = 0.0;
        }

        if raw.obs.data[0].time.sec != 0 && raw.obs.data[0].time.timediff(&raw.time).abs() > 1e-9 {
            raw.obs.n = 0;
        }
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
            e.l[idx] = -adr;
            e.p[idx] = psr;
            e.d[idx] = mrtk_rtcm::msm::obsd_doppler(dop);
            e.snr[idx] = (snr / SNR_UNIT + 0.5) as u16;
            e.lli[idx] = lli;
            e.code[idx] = code;
        }
    }
    raw_selglol2(raw);
    1
}

/// fidelity: decode_rawephemb — OEM4 GPS raw LNAV ephemeris (id 41)
pub fn decode_rawephemb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 102 {
        return -1;
    }
    let prn = u4l(&raw.buff[base..]) as i32;
    let sat = satno_nov(SYS_GPS, prn);
    if sat == 0 {
        return -1;
    }
    let Some(mut eph) =
        mrtk_nav::lnav::decode_frame_eph(&raw.buff[base + 12..base + 102], |week| {
            mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
        })
    else {
        return -1;
    };
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && eph.iode == raw.nav_eph[idx].iode
        && eph.iodc == raw.nav_eph[idx].iodc
    {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_qzssrawephemb — OEM4 QZSS raw LNAV ephemeris (id 1331)
pub fn decode_qzssrawephemb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 102 {
        return -1;
    }
    let prn = u4l(&raw.buff[base..]) as i32;
    let sat = satno_nov(SYS_QZS, prn);
    if sat == 0 {
        return -1;
    }
    let Some(mut eph) =
        mrtk_nav::lnav::decode_frame_eph(&raw.buff[base + 12..base + 102], |week| {
            mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
        })
    else {
        return 0;
    };
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && eph.iodc == raw.nav_eph[idx].iodc
        && eph.iode == raw.nav_eph[idx].iode
    {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_ionutcb — OEM4 GPS ionosphere and UTC parameters (id 8)
pub fn decode_ionutcb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 108 {
        return -1;
    }
    for i in 0..8 {
        raw.ion_gps[i] = r8l(&raw.buff[base + i * 8..]);
    }
    raw.utc_gps[0] = r8l(&raw.buff[base + 72..]);
    raw.utc_gps[1] = r8l(&raw.buff[base + 80..]);
    raw.utc_gps[2] = u4l(&raw.buff[base + 68..]) as f64;
    raw.utc_gps[3] = u4l(&raw.buff[base + 64..]) as f64;
    raw.utc_gps[4] = i4l(&raw.buff[base + 96..]) as f64;
    raw.utc_gps[5] = u4l(&raw.buff[base + 88..]) as f64;
    raw.utc_gps[6] = u4l(&raw.buff[base + 92..]) as f64;
    raw.utc_gps[7] = i4l(&raw.buff[base + 100..]) as f64;
    9
}

/// fidelity: adjweek — nearest week for a time-of-week against receiver time
fn adjweek(time: mrtk_core::time::Gtime, tow: f64) -> mrtk_core::time::Gtime {
    let (week, tow_p) = time.time2gpst();
    let mut tow = tow;
    if tow < tow_p - 302400.0 {
        tow += 604800.0;
    } else if tow > tow_p + 302400.0 {
        tow -= 604800.0;
    }
    mrtk_core::time::Gtime::gpst(week, tow)
}

fn take_u1(b: &[u8], p: &mut usize) -> u8 {
    let v = b[*p];
    *p += 1;
    v
}
fn take_u2(b: &[u8], p: &mut usize) -> u16 {
    let v = u2l(&b[*p..]);
    *p += 2;
    v
}
fn take_u4(b: &[u8], p: &mut usize) -> u32 {
    let v = u4l(&b[*p..]);
    *p += 4;
    v
}
fn take_r8(b: &[u8], p: &mut usize) -> f64 {
    let v = r8l(&b[*p..]);
    *p += 8;
    v
}

fn finish_gal_week(eph: &mut mrtk_nav::eph::Eph, time: mrtk_core::time::Gtime, toc_sec: f64) {
    let (week, _) = time.time2gpst();
    eph.week = week; /* gps-week = gal-week */
    eph.toe = mrtk_core::time::Gtime::gpst(eph.week, eph.toes);
    let tt = eph.toe.timediff(&time);
    if tt < -302400.0 {
        eph.week += 1;
    } else if tt > 302400.0 {
        eph.week -= 1;
    }
    eph.toe = mrtk_core::time::Gtime::gpst(eph.week, eph.toes);
    eph.toc = adjweek(time, toc_sec);
    eph.ttr = time;
}

/// fidelity: decode_galephemerisb — OEM4 combined Galileo ephemeris (id 1122)
pub fn decode_galephemerisb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 220 {
        return -1;
    }
    let mut sel_eph = 3; /* 1:I/NAV+2:F/NAV */
    if raw.opt.contains("-GALINAV") {
        sel_eph = 1;
    }
    if raw.opt.contains("-GALFNAV") {
        sel_eph = 2;
    }
    let b = raw.buff[base..base + 220].to_vec();
    let mut p = 0usize;
    let prn = take_u4(&b, &mut p) as i32;
    let rcv_fnav = take_u4(&b, &mut p) & 1;
    let _rcv_inav = take_u4(&b, &mut p) & 1;
    let svh_e1b = (take_u1(&b, &mut p) & 3) as i32;
    let svh_e5a = (take_u1(&b, &mut p) & 3) as i32;
    let svh_e5b = (take_u1(&b, &mut p) & 3) as i32;
    let dvs_e1b = (take_u1(&b, &mut p) & 1) as i32;
    let dvs_e5a = (take_u1(&b, &mut p) & 1) as i32;
    let dvs_e5b = (take_u1(&b, &mut p) & 1) as i32;
    let sva = take_u1(&b, &mut p) as i32;
    p += 1;
    let iode = take_u4(&b, &mut p) as i32;
    let toes = take_u4(&b, &mut p) as f64;
    let sqrt_a = take_r8(&b, &mut p);
    let deln = take_r8(&b, &mut p);
    let m0 = take_r8(&b, &mut p);
    let ecc = take_r8(&b, &mut p);
    let omg = take_r8(&b, &mut p);
    let cuc = take_r8(&b, &mut p);
    let cus = take_r8(&b, &mut p);
    let crc = take_r8(&b, &mut p);
    let crs = take_r8(&b, &mut p);
    let cic = take_r8(&b, &mut p);
    let cis = take_r8(&b, &mut p);
    let i0 = take_r8(&b, &mut p);
    let idot = take_r8(&b, &mut p);
    let omg0 = take_r8(&b, &mut p);
    let omgd = take_r8(&b, &mut p);
    let toc_fnav = take_u4(&b, &mut p) as f64;
    let af0_fnav = take_r8(&b, &mut p);
    let af1_fnav = take_r8(&b, &mut p);
    let af2_fnav = take_r8(&b, &mut p);
    let toc_inav = take_u4(&b, &mut p) as f64;
    let af0_inav = take_r8(&b, &mut p);
    let af1_inav = take_r8(&b, &mut p);
    let af2_inav = take_r8(&b, &mut p);
    let tgd0 = take_r8(&b, &mut p);
    let tgd1 = take_r8(&b, &mut p);

    let sat = satno_nov(SYS_GAL, prn);
    if sat == 0 {
        return -1;
    }
    let set = if rcv_fnav != 0 { 1usize } else { 0usize };
    if (sel_eph & 1) == 0 && set == 0 {
        return 0;
    }
    if (sel_eph & 2) == 0 && set == 1 {
        return 0;
    }
    let mut eph = mrtk_nav::eph::Eph {
        sat,
        type_: set as i32,
        iode,
        iodc: iode,
        sva,
        svh: (svh_e5b << 7)
            | (dvs_e5b << 6)
            | (svh_e5a << 4)
            | (dvs_e5a << 3)
            | (svh_e1b << 1)
            | dvs_e1b,
        code: if set != 0 {
            (1 << 1) + (1 << 8)
        } else {
            (1 << 0) + (1 << 2) + (1 << 9)
        },
        a: sqrt_a * sqrt_a,
        e: ecc,
        i0,
        omg0,
        omg,
        m0,
        deln,
        omgd,
        idot,
        crc,
        crs,
        cuc,
        cus,
        cic,
        cis,
        toes,
        f0: if set != 0 { af0_fnav } else { af0_inav },
        f1: if set != 0 { af1_fnav } else { af1_inav },
        f2: if set != 0 { af2_fnav } else { af2_inav },
        tgd: [tgd0, tgd1, 0.0, 0.0, 0.0, 0.0],
        ..Default::default()
    };
    finish_gal_week(
        &mut eph,
        raw.time,
        if set != 0 { toc_fnav } else { toc_inav },
    );
    let idx = (sat - 1) as usize + 231 * set;
    if !raw.opt.contains("-EPHALL")
        && eph.iode == raw.nav_eph[idx].iode
        && eph.toe.timediff(&raw.nav_eph[idx].toe) == 0.0
        && eph.toc.timediff(&raw.nav_eph[idx].toc) == 0.0
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = set as i32;
    2
}

/// fidelity: decode_galinavephemerisb — OEM4 Galileo I/NAV ephemeris (id 1309)
pub fn decode_galinavephemerisb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 184 {
        return -1;
    }
    let b = raw.buff[base..base + 184].to_vec();
    let mut p = 0usize;
    let prn = take_u4(&b, &mut p) as i32;
    let svh_e5b = (take_u1(&b, &mut p) & 3) as i32;
    let dvs_e5b = (take_u1(&b, &mut p) & 1) as i32;
    p += 2;
    let svh_e1b = (take_u1(&b, &mut p) & 3) as i32;
    let dvs_e1b = (take_u1(&b, &mut p) & 1) as i32;
    p += 2;
    let iode = take_u2(&b, &mut p) as i32;
    let sva = take_u1(&b, &mut p) as i32;
    let src_inav = take_u1(&b, &mut p) as i32;
    let toes = take_u4(&b, &mut p) as f64;
    let toc_inav = take_u4(&b, &mut p) as f64;
    let m0 = take_r8(&b, &mut p);
    let deln = take_r8(&b, &mut p);
    let ecc = take_r8(&b, &mut p);
    let sqrt_a = take_r8(&b, &mut p);
    let i0 = take_r8(&b, &mut p);
    let idot = take_r8(&b, &mut p);
    let omg0 = take_r8(&b, &mut p);
    let omg = take_r8(&b, &mut p);
    let omgd = take_r8(&b, &mut p);
    let cuc = take_r8(&b, &mut p);
    let cus = take_r8(&b, &mut p);
    let crc = take_r8(&b, &mut p);
    let crs = take_r8(&b, &mut p);
    let cic = take_r8(&b, &mut p);
    let cis = take_r8(&b, &mut p);
    let f0 = take_r8(&b, &mut p);
    let f1 = take_r8(&b, &mut p);
    let f2 = take_r8(&b, &mut p);
    let tgd0 = take_r8(&b, &mut p);
    let tgd1 = take_r8(&b, &mut p);

    let sat = satno_nov(SYS_GAL, prn);
    if sat == 0 {
        return -1;
    }
    let mut eph = mrtk_nav::eph::Eph {
        sat,
        type_: 0,
        iode,
        iodc: iode,
        sva,
        svh: (svh_e5b << 4) | (dvs_e5b << 3) | (svh_e1b << 1) | dvs_e1b,
        /* fidelity: upstream writes src_inav & 1<<0 + src_inav & 2<<2; C
        precedence makes the second term src_inav & (2<<2), yielding 513 for
        src=3. This is reproduced deliberately rather than parenthesized. */
        code: (src_inav & (1 << 0)) + (src_inav & (2 << 2)) + (1 << 9),
        a: sqrt_a * sqrt_a,
        e: ecc,
        i0,
        omg0,
        omg,
        m0,
        deln,
        omgd,
        idot,
        crc,
        crs,
        cuc,
        cus,
        cic,
        cis,
        toes,
        f0,
        f1,
        f2,
        tgd: [tgd0, tgd1, 0.0, 0.0, 0.0, 0.0],
        ..Default::default()
    };
    finish_gal_week(&mut eph, raw.time, toc_inav);
    /* fidelity: upstream compares the F/NAV bank but writes the I/NAV bank;
    this asymmetry is preserved and recorded as an upstream defect */
    let cmp_idx = (sat - 1) as usize + 231;
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && eph.iode == raw.nav_eph[cmp_idx].iode
        && eph.toe.timediff(&raw.nav_eph[cmp_idx].toe) == 0.0
        && eph.toc.timediff(&raw.nav_eph[cmp_idx].toc) == 0.0
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_galclockb — OEM4 Galileo UTC parameters (id 1121)
pub fn decode_galclockb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 64 {
        return -1;
    }
    let b = raw.buff[base..base + 64].to_vec();
    let mut p = 0usize;
    let a0 = take_r8(&b, &mut p);
    let a1 = take_r8(&b, &mut p);
    let dtls = i4l(&b[p..]) as f64;
    p += 4;
    let tot = take_u4(&b, &mut p) as f64;
    let wnt = take_u4(&b, &mut p) as f64;
    let wnlsf = take_u4(&b, &mut p) as f64;
    let dn = take_u4(&b, &mut p) as f64;
    let dtlsf = take_u4(&b, &mut p) as f64;
    raw.utc_gal = [a0, a1, tot, wnt, dtls, wnlsf, dn, dtlsf];
    9
}

/// fidelity: decode_galionob — OEM4 Galileo NeQuick ionosphere coefficients (id 1127)
pub fn decode_galionob(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 29 {
        return -1;
    }
    for i in 0..3 {
        raw.ion_gal[i] = r8l(&raw.buff[base + i * 8..]);
    }
    9
}

/// fidelity: decode_bdsephemerisb — OEM4 BeiDou decoded ephemeris (id 1696)
pub fn decode_bdsephemerisb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 196 {
        return -1;
    }
    let b = raw.buff[base..base + 196].to_vec();
    let mut p = 0usize;
    let prn = take_u4(&b, &mut p) as i32;
    let week = take_u4(&b, &mut p) as i32;
    let ura = take_r8(&b, &mut p);
    let svh = (take_u4(&b, &mut p) & 1) as i32;
    let tgd0 = take_r8(&b, &mut p);
    let tgd1 = take_r8(&b, &mut p);
    let iodc = take_u4(&b, &mut p) as i32;
    let toc_sec = take_u4(&b, &mut p) as f64;
    let f0 = take_r8(&b, &mut p);
    let f1 = take_r8(&b, &mut p);
    let f2 = take_r8(&b, &mut p);
    let iode = take_u4(&b, &mut p) as i32;
    let toes = take_u4(&b, &mut p) as f64;
    let sqrt_a = take_r8(&b, &mut p);
    let ecc = take_r8(&b, &mut p);
    let omg = take_r8(&b, &mut p);
    let deln = take_r8(&b, &mut p);
    let m0 = take_r8(&b, &mut p);
    let omg0 = take_r8(&b, &mut p);
    let omgd = take_r8(&b, &mut p);
    let i0 = take_r8(&b, &mut p);
    let idot = take_r8(&b, &mut p);
    let cuc = take_r8(&b, &mut p);
    let cus = take_r8(&b, &mut p);
    let crc = take_r8(&b, &mut p);
    let crs = take_r8(&b, &mut p);
    let cic = take_r8(&b, &mut p);
    let cis = take_r8(&b, &mut p);

    let sat = satno_nov(SYS_CMP, prn);
    if sat == 0 {
        return -1;
    }
    let mut eph = mrtk_nav::eph::Eph {
        sat,
        type_: if (6..=58).contains(&prn) { 0 } else { 1 },
        iode,
        iodc,
        sva: mrtk_io::rinex_nav::uraindex_pub(ura),
        svh,
        week,
        a: sqrt_a * sqrt_a,
        e: ecc,
        i0,
        omg0,
        omg,
        m0,
        deln,
        omgd,
        idot,
        crc,
        crs,
        cuc,
        cus,
        cic,
        cis,
        toes,
        f0,
        f1,
        f2,
        tgd: [tgd0, tgd1, 0.0, 0.0, 0.0, 0.0],
        ..Default::default()
    };
    eph.toe = mrtk_core::time::Gtime::bdt(week, eph.toes).bdt2gpst();
    eph.toc = mrtk_core::time::Gtime::bdt(week, toc_sec).bdt2gpst();
    eph.ttr = raw.time;
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[idx].toe.timediff(&eph.toe) == 0.0
        && raw.nav_eph[idx].toc.timediff(&eph.toc) == 0.0
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_navicephemerisb — OEM4 NavIC decoded ephemeris (id 2123)
pub fn decode_navicephemerisb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 204 {
        return -1;
    }
    let b = raw.buff[base..base + 204].to_vec();
    let mut p = 0usize;
    let prn = take_u4(&b, &mut p) as i32;
    let week_irnss = take_u4(&b, &mut p) as i32;
    let f0 = take_r8(&b, &mut p);
    let f1 = take_r8(&b, &mut p);
    let f2 = take_r8(&b, &mut p);
    let sva = take_u4(&b, &mut p) as i32;
    let toc_sec = take_u4(&b, &mut p) as f64;
    let tgd0 = take_r8(&b, &mut p);
    let deln = take_r8(&b, &mut p);
    let iode = take_u4(&b, &mut p) as i32;
    let _rsv = take_u4(&b, &mut p);
    let l5_health = (take_u4(&b, &mut p) & 1) as i32;
    let s_health = (take_u4(&b, &mut p) & 1) as i32;
    let cuc = take_r8(&b, &mut p);
    let cus = take_r8(&b, &mut p);
    let cic = take_r8(&b, &mut p);
    let cis = take_r8(&b, &mut p);
    let crc = take_r8(&b, &mut p);
    let crs = take_r8(&b, &mut p);
    let idot = take_r8(&b, &mut p);
    let _rsv = take_u4(&b, &mut p);
    let m0 = take_r8(&b, &mut p);
    let toes = take_u4(&b, &mut p) as f64;
    let ecc = take_r8(&b, &mut p);
    let sqrt_a = take_r8(&b, &mut p);
    let omg0 = take_r8(&b, &mut p);
    let omg = take_r8(&b, &mut p);
    let omgd = take_r8(&b, &mut p);
    let i0 = take_r8(&b, &mut p);
    let _rsv = take_u4(&b, &mut p);
    let _alert = take_u4(&b, &mut p);
    let _autonav = take_u4(&b, &mut p);

    if toc_sec != toes {
        return -1;
    }
    let sat = satno_nov(SYS_IRN, prn);
    if sat == 0 {
        return 0; /* fidelity: upstream returns 0 here, unlike most sat errors */
    }
    let week = week_irnss + 1024; /* irnss-week -> gps-week */
    let mut eph = mrtk_nav::eph::Eph {
        sat,
        type_: 0,
        iode,
        iodc: iode,
        sva,
        svh: (l5_health << 1) | s_health,
        week,
        a: sqrt_a * sqrt_a,
        e: ecc,
        i0,
        omg0,
        omg,
        m0,
        deln,
        omgd,
        idot,
        crc,
        crs,
        cuc,
        cus,
        cic,
        cis,
        toes,
        f0,
        f1,
        f2,
        tgd: [tgd0, 0.0, 0.0, 0.0, 0.0, 0.0],
        ..Default::default()
    };
    eph.toe = mrtk_core::time::Gtime::gpst(week, eph.toes);
    eph.toc = mrtk_core::time::Gtime::gpst(week, toc_sec);
    eph.ttr = raw.time;
    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[idx].toe.timediff(&eph.toe) == 0.0
        && raw.nav_eph[idx].iode == eph.iode
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_qzssrawsubframeb — OEM4 QZSS raw LNAV subframe assembly (id 1330)
pub fn decode_qzssrawsubframeb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 44 {
        return -1;
    }
    let prn = u4l(&raw.buff[base..]) as i32;
    let id = u4l(&raw.buff[base + 4..]) as usize;
    let sat = satno_nov(SYS_QZS, prn);
    if sat == 0 {
        return -1;
    }
    if !(1..=5).contains(&id) {
        return -1;
    }
    let idx = (sat - 1) as usize;
    raw.subfrm[idx][(id - 1) * 30..id * 30].copy_from_slice(&raw.buff[base + 8..base + 38]);

    if id == 3 {
        let Some(mut eph) = mrtk_nav::lnav::decode_frame_eph(&raw.subfrm[idx], |week| {
            mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
        }) else {
            return 0;
        };
        if !raw.opt.contains("-EPHALL")
            && eph.iodc == raw.nav_eph[idx].iodc
            && eph.iode == raw.nav_eph[idx].iode
        {
            return 0;
        }
        eph.sat = sat;
        raw.nav_eph[idx] = eph;
        raw.ephsat = sat;
        raw.ephset = 0;
        return 2;
    }
    if id == 4 || id == 5 {
        let Some((ion, mut utc)) = mrtk_nav::lnav::decode_frame_ionutc(&raw.subfrm[idx]) else {
            return 0;
        };
        mrtk_nav::lnav::adj_utcweek(raw.time, &mut utc);
        raw.ion_qzs = ion;
        raw.utc_qzs = utc;
        return 9;
    }
    0
}

/// fidelity: decode_qzssephemerisb — OEM4 decoded QZSS LNAV ephemeris (id 1336)
pub fn decode_qzssephemerisb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 228 {
        return -1;
    }
    let b = &raw.buff[base..];
    let prn = u4l(b) as i32;
    let mut eph = mrtk_nav::eph::Eph {
        svh: u4l(&b[12..]) as i32,
        iode: u4l(&b[16..]) as i32,
        week: u4l(&b[24..]) as i32,
        ..Default::default()
    };
    let iode2 = u4l(&b[20..]) as i32;
    eph.toes = r8l(&b[32..]);
    eph.a = r8l(&b[40..]);
    eph.deln = r8l(&b[48..]);
    eph.m0 = r8l(&b[56..]);
    eph.e = r8l(&b[64..]);
    eph.omg = r8l(&b[72..]);
    eph.cuc = r8l(&b[80..]);
    eph.cus = r8l(&b[88..]);
    eph.crc = r8l(&b[96..]);
    eph.crs = r8l(&b[104..]);
    eph.cic = r8l(&b[112..]);
    eph.cis = r8l(&b[120..]);
    eph.i0 = r8l(&b[128..]);
    eph.idot = r8l(&b[136..]);
    eph.omg0 = r8l(&b[144..]);
    eph.omgd = r8l(&b[152..]);
    eph.iodc = u4l(&b[160..]) as i32;
    let toc = r8l(&b[164..]);
    eph.tgd[0] = r8l(&b[172..]);
    eph.f0 = r8l(&b[180..]);
    eph.f1 = r8l(&b[188..]);
    eph.f2 = r8l(&b[196..]);
    let ura = r8l(&b[216..]);
    let fit = b[224];

    if iode2 != eph.iode {
        return -1;
    }
    let sat = satno_nov(SYS_QZS, prn);
    if sat == 0 {
        return 0;
    }
    eph.sat = sat;
    eph.type_ = 0;
    eph.sva = mrtk_io::rinex_nav::uraindex_pub(if ura <= 0.0 { 6144.0 } else { ura.sqrt() });
    eph.fit = if fit != 0 { 4.0 } else { 2.0 };
    eph.code = 2;
    eph.flag = 1;
    eph.toe = mrtk_core::time::Gtime::gpst(eph.week, eph.toes);
    eph.toc = mrtk_core::time::Gtime::gpst(eph.week, toc);
    eph.ttr = raw.time;

    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[idx].toe.timediff(&eph.toe) == 0.0
        && raw.nav_eph[idx].iode == eph.iode
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_qzssionutcb — OEM4 QZSS ionosphere and UTC parameters (id 1347)
pub fn decode_qzssionutcb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 108 {
        return -1;
    }
    for i in 0..8 {
        raw.ion_qzs[i] = r8l(&raw.buff[base + i * 8..]);
    }
    raw.utc_qzs[0] = r8l(&raw.buff[base + 72..]);
    raw.utc_qzs[1] = r8l(&raw.buff[base + 80..]);
    raw.utc_qzs[2] = u4l(&raw.buff[base + 68..]) as f64;
    raw.utc_qzs[3] = u4l(&raw.buff[base + 64..]) as f64;
    raw.utc_qzs[4] = i4l(&raw.buff[base + 96..]) as f64;
    9
}

/// fidelity: decode_rawwaasframeb — OEM4 raw SBAS/QZSS L1S frame (ids 287/973)
pub fn decode_rawwaasframeb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 48 {
        return -1;
    }
    let prn = u4l(&raw.buff[base + 4..]) as i32;
    if !(120..=158).contains(&prn) && !(183..=191).contains(&prn) {
        return 0;
    }
    let (week, tow) = raw.time.time2gpst();
    raw.sbs_week = week;
    raw.sbs_tow = tow as i32;
    raw.sbs_prn = prn;
    raw.sbs_band = 0;
    raw.sbs_msg[..29].copy_from_slice(&raw.buff[base + 12..base + 41]);
    raw.sbs_msg[28] &= 0xC0;
    3
}

/// fidelity: decode_gpsephemb — OEM4 decoded GPS LNAV ephemeris (id 7)
pub fn decode_gpsephemb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 224 {
        return -1;
    }
    let b = &raw.buff[base..];
    let prn = u4l(b) as i32;
    let mut eph = mrtk_nav::eph::Eph {
        svh: u4l(&b[12..]) as i32,
        iode: u4l(&b[16..]) as i32,
        week: u4l(&b[24..]) as i32,
        ..Default::default()
    };
    let iode2 = u4l(&b[20..]) as i32;
    eph.toes = r8l(&b[32..]);
    eph.a = r8l(&b[40..]);
    eph.deln = r8l(&b[48..]);
    eph.m0 = r8l(&b[56..]);
    eph.e = r8l(&b[64..]);
    eph.omg = r8l(&b[72..]);
    eph.cuc = r8l(&b[80..]);
    eph.cus = r8l(&b[88..]);
    eph.crc = r8l(&b[96..]);
    eph.crs = r8l(&b[104..]);
    eph.cic = r8l(&b[112..]);
    eph.cis = r8l(&b[120..]);
    eph.i0 = r8l(&b[128..]);
    eph.idot = r8l(&b[136..]);
    eph.omg0 = r8l(&b[144..]);
    eph.omgd = r8l(&b[152..]);
    eph.iodc = u4l(&b[160..]) as i32;
    let toc = r8l(&b[164..]);
    eph.tgd[0] = r8l(&b[172..]);
    eph.f0 = r8l(&b[180..]);
    eph.f1 = r8l(&b[188..]);
    eph.f2 = r8l(&b[196..]);
    eph.code = u4l(&b[204..]) as i32;
    let ura = r8l(&b[216..]);

    if toc != eph.toes || iode2 != eph.iode {
        return -1;
    }
    let sat = satno_nov(SYS_GPS, prn);
    if sat == 0 {
        return 0;
    }
    eph.sat = sat;
    eph.type_ = 0;
    eph.sva = mrtk_io::rinex_nav::uraindex_pub(if ura <= 0.0 { 6144.0 } else { ura.sqrt() });
    eph.toe = mrtk_core::time::Gtime::gpst(eph.week, eph.toes);
    eph.toc = mrtk_core::time::Gtime::gpst(eph.week, toc);
    eph.ttr = raw.time;

    let idx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && raw.nav_eph[idx].toe.timediff(&eph.toe) == 0.0
        && raw.nav_eph[idx].iode == eph.iode
    {
        return 0;
    }
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_gloephemerisb — OEM4 decoded GLONASS ephemeris (id 723)
pub fn decode_gloephemerisb(raw: &mut Raw) -> i32 {
    let base = OEM4HLEN;
    if raw.len < base + 144 {
        return -1;
    }
    let b = &raw.buff[base..];
    let prn = u2l(b) as i32 - 37;
    let sat = satno_nov(SYS_GLO, prn);
    if sat == 0 {
        return -1;
    }
    let mut geph = mrtk_nav::eph::Geph {
        frq: u2l(&b[2..]) as i32 - 7,
        ..Default::default()
    };
    let type_ = b[4] as i32;
    let week = u2l(&b[6..]) as i32;
    let tow = (u4l(&b[8..]) as f64 / 1000.0 + 0.5).floor();
    let toff = u4l(&b[12..]) as f64;
    geph.iode = (u4l(&b[20..]) & 0x7F) as i32;
    geph.svh = if u4l(&b[24..]) < 4 { 0 } else { 1 };
    for i in 0..3 {
        geph.pos[i] = r8l(&b[28 + i * 8..]);
        geph.vel[i] = r8l(&b[52 + i * 8..]);
        geph.acc[i] = r8l(&b[76 + i * 8..]);
    }
    geph.taun = r8l(&b[100..]);
    geph.dtaun = r8l(&b[108..]);
    geph.gamn = r8l(&b[116..]);
    let mut tof = u4l(&b[124..]) as f64 - toff;
    let p = u4l(&b[128..]) & 3;
    geph.sva = u4l(&b[132..]) as i32;
    geph.age = u4l(&b[136..]) as i32;
    let flags = u4l(&b[140..]);
    geph.flags = (((type_ >= 1) as u32) << 7)
        .wrapping_add(flags << 2)
        .wrapping_add(p) as i32;
    geph.toe = mrtk_core::time::Gtime::gpst(week, tow);
    tof += (tow / 86400.0).floor() * 86400.0;
    if tof < tow - 43200.0 {
        tof += 86400.0;
    } else if tof > tow + 43200.0 {
        tof -= 86400.0;
    }
    geph.tof = mrtk_core::time::Gtime::gpst(week, tof);

    let idx = (prn - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && (geph.toe.timediff(&raw.nav_geph[idx].toe)).abs() < 1.0
        && geph.svh == raw.nav_geph[idx].svh
    {
        return 0;
    }
    geph.sat = sat;
    raw.nav_geph[idx] = geph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_oem3 — xor checksum gate then dispatch
pub fn decode_oem3(raw: &mut Raw) -> i32 {
    let type_ = u32::from_le_bytes(raw.buff[4..8].try_into().unwrap());
    if xorsum(&raw.buff, raw.len) != 0 {
        return -1;
    }
    match type_ {
        14 => decode_repb(raw),
        16 => decode_ionb(raw),
        17 => decode_utcb(raw),
        32 => decode_rgeb(raw),
        54 => decode_frmb(raw),
        65 => decode_rged(raw),
        _ => 0,
    }
}
