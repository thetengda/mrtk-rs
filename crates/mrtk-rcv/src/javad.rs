//! fidelity: mrtk_rcv_javad.c — JAVAD receiver protocol. Current slice:
//! upstream byte-class frame machine, receiver date/time priming, explicit ephemeris lanes,
//! GPS UTC and ionosphere, and measurement-slot assembly. Raw navigation-data
//! families and checksum/length/CNAV/ET negative gates now have synthetic
//! upstream oracles; resync, TC-loss, and broader option matrices remain corpus-driven gaps.

use crate::sbf::{raw_glol2code, raw_selglol2, Raw};
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_rtcm::ephdec::{adjgpsweek, timeget};
use mrtk_rtcm::msm::{
    code2freq_idx_plan, code2freq_plan, satno_of, Obs, CLIGHT, CODE_L1C, CODE_L1P, CODE_L1W,
    CODE_L1X, CODE_L1Z, CODE_L2C, CODE_L2I, CODE_L2P, CODE_L2W, CODE_L2X, CODE_L3X, CODE_L5X,
    CODE_L6I, CODE_L6X, CODE_L7I, CODE_L7X, CODE_L8X, MAXOBS, MAXSAT, NEXOBS, NFREQ, SNR_UNIT,
    SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_IRN, SYS_QZS, SYS_SBS,
};

pub const MAXRAWLEN: usize = 16384;
#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;

/// fidelity: JAVAD receiver-private measurement assembly state
#[derive(Clone)]
pub struct JavadState {
    pub tod: i32,
    pub tbase: i32,
    pub obuf: Obs,
    pub prca: [f64; MAXSAT],
    pub dpca: [f64; MAXSAT],
    pub freqn: [i8; MAXOBS],
}
impl Default for JavadState {
    fn default() -> Self {
        Self {
            tod: -1,
            tbase: 0,
            obuf: Obs::default(),
            prca: [0.0; MAXSAT],
            dpca: [0.0; MAXSAT],
            freqn: [0; MAXOBS],
        }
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

fn is_meas(sig: u8) -> bool {
    matches!(sig, b'c' | b'C' | b'1' | b'2' | b'3' | b'5' | b'l')
}

fn satsys(sat: i32) -> i32 {
    match sat {
        1..=32 => SYS_GPS,
        33..=59 => SYS_GLO,
        60..=95 => SYS_GAL,
        96..=105 => SYS_QZS,
        106..=168 => SYS_CMP,
        169..=182 => SYS_IRN,
        183..=221 => SYS_SBS,
        _ => 0,
    }
}

/// fidelity: sig2idx — compact two-character signal class to canonical code
/// and primary frequency index, gated by the receiver signal plan
fn sig2idx(raw: &Raw, sys: i32, sig: u8) -> Option<(u8, i32)> {
    let col = match sig {
        b'c' | b'C' => 0,
        b'1' => 1,
        b'2' => 2,
        b'3' => 3,
        b'5' => 4,
        b'l' => 5,
        _ => return None,
    };
    let row = match sys {
        SYS_GPS => 0,
        SYS_QZS => 1,
        SYS_SBS => 2,
        SYS_GAL => 3,
        SYS_GLO => 4,
        SYS_CMP => 5,
        SYS_IRN => 6,
        _ => return None,
    };
    let codes: [[u8; 6]; 7] = [
        [CODE_L1C, CODE_L1W, CODE_L2W, CODE_L2X, CODE_L5X, CODE_L1X],
        [CODE_L1C, CODE_L1Z, CODE_L6X, CODE_L2X, CODE_L5X, CODE_L1X],
        [CODE_L1C, 0, 0, 0, CODE_L5X, 0],
        [CODE_L1X, CODE_L8X, CODE_L7X, CODE_L6X, CODE_L5X, 0],
        [CODE_L1C, CODE_L1P, CODE_L2P, CODE_L2C, CODE_L3X, 0],
        [CODE_L2I, 0, CODE_L7I, CODE_L6I, CODE_L5X, CODE_L1X],
        [0, 0, 0, 0, CODE_L5X, 0],
    ];
    let code = codes[row][col];
    if code == 0 {
        return None;
    }
    let idx = code2freq_idx_plan(sys, code, &raw.sigplan);
    if (0..NFREQ as i32).contains(&idx) {
        Some((code, idx))
    } else {
        None
    }
}

/// fidelity: checkpri — JAVAD primary/extended slot arbitration
fn checkpri(raw: &Raw, sys: i32, code: u8, idx: i32) -> i32 {
    let nex = NEXOBS as i32;
    let nfreq = NFREQ as i32;
    if sys == SYS_GPS {
        if raw.opt.contains("-GL1W") && idx == 0 {
            return if code == CODE_L1W { 0 } else { -1 };
        }
        if raw.opt.contains("-GL1X") && idx == 0 {
            return if code == CODE_L1X { 0 } else { -1 };
        }
        if raw.opt.contains("-GL2X") && idx == 1 {
            return if code == CODE_L2X { 1 } else { -1 };
        }
        if code == CODE_L1W {
            return if nex < 1 { -1 } else { nfreq };
        }
        if code == CODE_L2X {
            return if nex < 2 { -1 } else { nfreq + 1 };
        }
        if code == CODE_L1X {
            return if nex < 3 { -1 } else { nfreq + 2 };
        }
    } else if sys == SYS_GLO {
        if raw.opt.contains("-RL1P") && idx == 0 {
            return if code == CODE_L1P { 0 } else { -1 };
        }
        if raw.opt.contains("-RL2C") && idx == 1 && raw_glol2code(raw) == 0 {
            return if code == CODE_L2C { 1 } else { -1 };
        }
        if code == CODE_L1P {
            return if nex < 1 { -1 } else { nfreq };
        }
        if code == CODE_L2C {
            return if nex < 2 { -1 } else { nfreq + 1 };
        }
    } else if sys == SYS_QZS {
        if raw.opt.contains("-JL1Z") && idx == 0 {
            return if code == CODE_L1Z { 0 } else { -1 };
        }
        if raw.opt.contains("-JL1X") && idx == 0 {
            return if code == CODE_L1X { 0 } else { -1 };
        }
        if code == CODE_L1Z {
            return if nex < 1 { -1 } else { nfreq };
        }
        if code == CODE_L1X {
            return if nex < 2 { -1 } else { nfreq + 1 };
        }
    }
    idx
}

fn settag(data: &mut mrtk_rtcm::msm::Obsd, time: Gtime) -> bool {
    if data.time.sec != 0 && data.time.timediff(&time).abs() > 5e-4 {
        return false;
    }
    data.time = time;
    true
}

/// fidelity: flushobuf — copy complete satellite slots then clear the buffer
fn flushobuf(raw: &mut Raw) -> i32 {
    let mut n = 0usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        if satsys(raw.javad.obuf.data[i].sat) == 0 {
            continue;
        }
        if raw.javad.obuf.data[i].time.sec == 0 {
            continue;
        }
        raw.obs.data[n] = raw.javad.obuf.data[i];
        n += 1;
    }
    raw.obs.n = n;
    raw_selglol2(raw);
    for i in 0..MAXOBS {
        raw.javad.obuf.data[i].time = Gtime::default();
        for j in 0..NFREQ + NEXOBS {
            raw.javad.obuf.data[i].l[j] = 0.0;
            raw.javad.obuf.data[i].p[j] = 0.0;
            raw.javad.obuf.data[i].d[j] = 0.0;
            raw.javad.obuf.data[i].snr[j] = 0;
            raw.javad.obuf.data[i].lli[j] = 0;
            raw.javad.obuf.data[i].code[j] = 0;
        }
    }
    raw.javad.prca.fill(0.0);
    raw.javad.dpca.fill(0.0);
    if n > 0 {
        1
    } else {
        0
    }
}

/// fidelity: decode_ET — receiver time event, using the observation buffer
fn decode_et(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) || raw.len < 10 {
        return -1;
    }
    if raw.javad.tod != u4l(&raw.buff[5..]) as i32 {
        return -1;
    }
    raw.javad.tod = -1;
    flushobuf(raw)
}

/// fidelity: decode_SI — measurement-slot satellite indices and GLONASS slot sentinels
fn decode_si(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) {
        return -1;
    }
    raw.javad.obuf.n = raw.len.saturating_sub(6);
    let n = raw.len.saturating_sub(6);
    for i in 0..n.min(MAXOBS) {
        let usi = u1l(&raw.buff[5 + i..]) as i32;
        let sat = if usi <= 0 {
            0
        } else if usi <= 37 {
            satno_of(SYS_GPS, usi)
        } else if usi <= 70 {
            255
        } else if usi <= 119 {
            satno_of(SYS_GAL, usi - 70)
        } else if usi <= 142 {
            satno_of(SYS_SBS, usi)
        } else if usi <= 192 {
            0
        } else if usi <= 197 {
            satno_of(SYS_QZS, usi)
        } else if usi <= 210 {
            0
        } else if usi <= 240 {
            satno_of(SYS_CMP, usi - 210)
        } else if usi <= 247 {
            satno_of(SYS_IRN, usi - 240)
        } else {
            0
        };
        raw.javad.obuf.data[i] = mrtk_rtcm::msm::Obsd {
            time: raw.time,
            sat,
            ..Default::default()
        };
        if sat == 255 {
            raw.javad.freqn[i] = (usi - 45) as i8;
        }
    }
    0
}

/// fidelity: decode_NN — ordered GLONASS satellite numbers for SI placeholder slots
fn decode_nn(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) {
        return -1;
    }
    let mut index = [0usize; MAXOBS];
    let mut n = 0usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        if raw.javad.obuf.data[i].sat == 255 {
            index[n] = i;
            n += 1;
        }
    }
    let ns = raw.len.saturating_sub(6);
    for i in 0..ns.min(n) {
        let slot = u1l(&raw.buff[5 + i..]) as i32;
        raw.javad.obuf.data[index[i]].sat = satno_of(SYS_GLO, slot);
    }
    0
}

/// fidelity: decode_Rx — absolute pseudoranges in seconds
fn decode_rx_long(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 8 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let pr = r8l(&raw.buff[p..]);
        p += 8;
        if pr == 0.0 {
            continue;
        }
        let sat = raw.javad.obuf.data[i].sat;
        let sys = satsys(sat);
        if sys == 0 || (sat - 1) as usize >= MAXSAT {
            continue;
        }
        let prm = pr * CLIGHT;
        if sig == b'C' {
            raw.javad.prca[(sat - 1) as usize] = prm;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.p[idx as usize] = prm;
            d.code[idx as usize] = code;
        }
    }
    0
}

/// fidelity: decode_rx — compact absolute pseudoranges with constellation offsets
fn decode_rx_short(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 4 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let pr = i4l(&raw.buff[p..]);
        p += 4;
        let sat = raw.javad.obuf.data[i].sat;
        let sys = satsys(sat);
        if sys == 0 || (sat - 1) as usize >= MAXSAT {
            continue;
        }
        if pr == 0x7fff_ffffu32 as i32 {
            continue;
        }
        let prm = if sys == SYS_SBS {
            (pr as f64 * 1e-11 + 0.125) * CLIGHT
        } else if sys == SYS_QZS {
            (pr as f64 * 2e-11 + 0.125) * CLIGHT
        } else if sys == SYS_CMP {
            (pr as f64 * 2e-11 + 0.105) * CLIGHT
        } else if sys == SYS_GAL {
            (pr as f64 * 2e-11 + 0.085) * CLIGHT
        } else if sys == SYS_IRN {
            (pr as f64 * 2e-11 + 0.105) * CLIGHT
        } else {
            (pr as f64 * 1e-11 + 0.075) * CLIGHT
        };
        if sig == b'c' {
            raw.javad.prca[(sat - 1) as usize] = prm;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.p[idx as usize] = prm;
            d.code[idx as usize] = code;
        }
    }
    0
}

/// fidelity: decode_xR — long relative pseudoranges anchored on C/A
fn decode_xr_long(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 4 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let pr = r4l(&raw.buff[p..]);
        p += 4;
        if pr == 0.0 {
            continue;
        }
        let sat = raw.javad.obuf.data[i].sat;
        let sys = satsys(sat);
        let sati = (sat - 1) as usize;
        if sys == 0 || sati >= MAXSAT || raw.javad.prca[sati] == 0.0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let prca = raw.javad.prca[sati];
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.p[idx as usize] = pr as f64 * CLIGHT + prca;
            d.code[idx as usize] = code;
        }
    }
    0
}

/// fidelity: decode_xr — short relative pseudoranges anchored on C/A
fn decode_xr_short(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 2 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let pr = i2l(&raw.buff[p..]) as i16;
        p += 2;
        if pr == 0x7fffu16 as i16 {
            continue;
        }
        let sat = raw.javad.obuf.data[i].sat;
        let sys = satsys(sat);
        let sati = (sat - 1) as usize;
        if sys == 0 || sati >= MAXSAT || raw.javad.prca[sati] == 0.0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let prm = (pr as f64 * 1e-11 + 2e-7) * CLIGHT + raw.javad.prca[sati];
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.p[idx as usize] = prm;
            d.code[idx as usize] = code;
        }
    }
    0
}

/// fidelity: decode_Px — absolute carrier phases
fn decode_px_long(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 8 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let cp = r8l(&raw.buff[p..]);
        p += 8;
        if cp == 0.0 {
            continue;
        }
        let sys = satsys(raw.javad.obuf.data[i].sat);
        if sys == 0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.l[idx as usize] = cp;
            d.code[idx as usize] = code;
        }
    }
    0
}

/// fidelity: decode_px — short absolute carrier phases in 1/1024 cycles
fn decode_px_short(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 4 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let cp = u4l(&raw.buff[p..]);
        p += 4;
        if cp == 0xffff_ffff {
            continue;
        }
        let sys = satsys(raw.javad.obuf.data[i].sat);
        if sys == 0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.l[idx as usize] = cp as f64 / 1024.0;
            d.code[idx as usize] = code;
        }
    }
    0
}

/// fidelity: decode_xP — long relative carrier phases anchored on C/A
fn decode_xp_long(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 4 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let rcp = r4l(&raw.buff[p..]);
        p += 4;
        if rcp == 0.0 {
            continue;
        }
        let sat = raw.javad.obuf.data[i].sat;
        let sys = satsys(sat);
        let sati = (sat - 1) as usize;
        if sys == 0 || sati >= MAXSAT || raw.javad.prca[sati] == 0.0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let freq = code2freq_plan(sys, code, raw.javad.freqn[i] as i32, &raw.sigplan);
            let prca = raw.javad.prca[sati];
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.l[idx as usize] = (rcp as f64 + prca / CLIGHT) * freq;
            d.code[idx as usize] = code;
        }
    }
    0
}

/// fidelity: decode_xp — short relative carrier phases anchored on C/A
fn decode_xp_short(raw: &mut Raw, sig: u8) -> i32 {
    const P2_40: f64 = 9.094_947_017_729_28e-13;
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 4 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let rcp = i4l(&raw.buff[p..]);
        p += 4;
        if rcp == 0x7fff_ffffu32 as i32 {
            continue;
        }
        let sat = raw.javad.obuf.data[i].sat;
        let sys = satsys(sat);
        let sati = (sat - 1) as usize;
        if sys == 0 || sati >= MAXSAT || raw.javad.prca[sati] == 0.0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let freq = code2freq_plan(sys, code, raw.javad.freqn[i] as i32, &raw.sigplan);
            let prca = raw.javad.prca[sati];
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.l[idx as usize] = (rcp as f64 * P2_40 + prca / CLIGHT) * freq;
            d.code[idx as usize] = code;
        }
    }
    0
}

/// fidelity: decode_Dx — absolute Doppler, with C/A Doppler anchor capture
fn decode_dx(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 4 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let dp = i4l(&raw.buff[p..]);
        p += 4;
        if dp == 0x7fff_ffffu32 as i32 {
            continue;
        }
        let sat = raw.javad.obuf.data[i].sat;
        let sys = satsys(sat);
        if sys == 0 || (sat - 1) as usize >= MAXSAT {
            continue;
        }
        let dop = -(dp as f64) * 1e-4;
        if sig == b'C' {
            raw.javad.dpca[(sat - 1) as usize] = dop;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.d[idx as usize] = dop as f32 as f64;
        }
    }
    0
}

/// fidelity: decode_xd — short relative Doppler anchored on C/A Doppler
fn decode_xd(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 2 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let rdp = i2l(&raw.buff[p..]) as i16;
        p += 2;
        if rdp == 0x7fffu16 as i16 {
            continue;
        }
        let sat = raw.javad.obuf.data[i].sat;
        let sys = satsys(sat);
        let sati = (sat - 1) as usize;
        if sys == 0 || sati >= MAXSAT || raw.javad.dpca[sati] == 0.0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let f1 = code2freq_plan(sys, CODE_L1X, raw.javad.freqn[i] as i32, &raw.sigplan);
            let fn_ = code2freq_plan(sys, code, raw.javad.freqn[i] as i32, &raw.sigplan);
            let dpca = raw.javad.dpca[sati];
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.d[idx as usize] = ((-(rdp as f64) + dpca * 1e4) * fn_ / f1 * 1e-4) as f32 as f64;
        }
    }
    0
}

/// fidelity: decode_Ex — carrier-to-noise in one byte units
#[allow(clippy::explicit_counter_loop)]
fn decode_ex(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let cnr = u1l(&raw.buff[p..]);
        p += 1;
        if cnr == 255 {
            continue;
        }
        let sys = satsys(raw.javad.obuf.data[i].sat);
        if sys == 0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.snr[idx as usize] = (cnr as f64 / SNR_UNIT + 0.5) as u16;
        }
    }
    0
}

/// fidelity: decode_xE — carrier-to-noise in quarter-dBHz bytes
#[allow(clippy::explicit_counter_loop)]
fn decode_xe(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let cnr = u1l(&raw.buff[p..]);
        p += 1;
        if cnr == 255 {
            continue;
        }
        let sys = satsys(raw.javad.obuf.data[i].sat);
        if sys == 0 {
            continue;
        }
        let Some((code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let d = &mut raw.javad.obuf.data[i];
            if !settag(d, time) {
                continue;
            }
            d.snr[idx as usize] = (cnr as f64 * 0.25 / SNR_UNIT + 0.5) as u16;
        }
    }
    0
}

/// fidelity: decode_Fx — upstream parses flags but has all LLI writes disabled
#[allow(clippy::explicit_counter_loop)]
fn decode_fx(raw: &mut Raw, sig: u8) -> i32 {
    if !is_meas(sig) || raw.javad.tod < 0 || raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 2 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let flags = u2l(&raw.buff[p..]);
        p += 1; /* fidelity: upstream advances one byte despite reading two */
        if flags == 0xffff {
            continue;
        }
        let sys = satsys(raw.javad.obuf.data[i].sat);
        if sys == 0 {
            continue;
        }
        let Some((_code, idx0)) = sig2idx(raw, sys, sig) else {
            continue;
        };
        let idx = checkpri(raw, sys, _code, idx0);
        if idx >= 0 && idx < (NFREQ + NEXOBS) as i32 {
            let time = raw.time;
            let d = &mut raw.javad.obuf.data[i];
            let _ = settag(d, time);
        }
    }
    0
}

/// fidelity: decode_TC — C/A continuous-tracking lock-time counter
fn decode_tc(raw: &mut Raw) -> i32 {
    if raw.javad.obuf.n == 0 {
        return 0;
    }
    if !checksum(&raw.buff, raw.len) || raw.len != raw.javad.obuf.n * 2 + 6 {
        return -1;
    }
    let mut p = 5usize;
    for i in 0..raw.javad.obuf.n.min(MAXOBS) {
        let tt = u2l(&raw.buff[p..]) as u16;
        p += 2;
        if tt == 0xffff {
            continue;
        }
        let time = raw.time;
        if !settag(&mut raw.javad.obuf.data[i], time) {
            continue;
        }
        let sat = raw.javad.obuf.data[i].sat;
        if satsys(sat) == 0 {
            continue;
        }
        let tt_p = raw.lockt[(sat - 1) as usize][0] as u16;
        if tt == 0 || tt < tt_p {
            raw.javad.obuf.data[i].lli[0] |= 1;
        }
        raw.lockt[(sat - 1) as usize][0] = tt as f64;
    }
    0
}

/// fidelity: decode_RT — receiver time-of-day priming and observation flush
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
    flushobuf(raw)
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

/// fidelity: decode_L1eph — assembled GPS/QZSS LNAV subframes 1-3
fn decode_l1eph(sat: i32, raw: &mut Raw) -> i32 {
    let Some(mut eph) = mrtk_nav::lnav::decode_frame_eph(&raw.subfrm[(sat - 1) as usize], |week| {
        adjgpsweek(week, timeget())
    }) else {
        return 0;
    };
    if !raw.opt.contains("-EPHALL")
        && eph.iode == raw.nav_eph[(sat - 1) as usize].iode
        && eph.iodc == raw.nav_eph[(sat - 1) as usize].iodc
    {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_L1ionutc — assembled LNAV page-18 ionosphere/UTC lane
fn decode_l1ionutc(sat: i32, raw: &mut Raw) -> i32 {
    let Some((ion, mut utc)) = mrtk_nav::lnav::decode_frame_ionutc(&raw.subfrm[(sat - 1) as usize])
    else {
        return 0;
    };
    mrtk_nav::lnav::adj_utcweek(raw.time, &mut utc);
    if satsys(sat) == SYS_QZS {
        raw.ion_qzs = ion;
        raw.utc_qzs = utc;
    } else {
        raw.ion_gps = ion;
        raw.utc_gps = utc;
    }
    9
}

/// fidelity: decode_L1nav — one parity-stripped LNAV subframe in ten little-endian words
fn decode_l1nav(buff: &[u8], len: usize, sat: i32, raw: &mut Raw) -> i32 {
    let sys = satsys(sat);
    if sys != SYS_GPS && sys != SYS_QZS {
        return -1;
    }
    if len < 10 {
        return -1;
    }
    let mut subfrm = [0u8; 30];
    for i in 0..10 {
        mrtk_rtcm::frame::setbitu(&mut subfrm, 24 * i, 24, (u4l(&buff[4 * i..]) >> 6) as u64);
    }
    let id = mrtk_rtcm::frame::getbitu(&subfrm, 43, 3) as usize;
    if !(1..=5).contains(&id) {
        return -1;
    }
    raw.subfrm[(sat - 1) as usize][(id - 1) * 30..id * 30].copy_from_slice(&subfrm);
    if id == 3 {
        decode_l1eph(sat, raw)
    } else if id == 4 || id == 5 {
        decode_l1ionutc(sat, raw)
    } else {
        0
    }
}

/// fidelity: decode_L2nav/decode_L5nav — CNAV preamble validation only upstream
fn decode_cnav(buff: &[u8], len: usize) -> i32 {
    let mut msg = [0u8; 1024];
    for i in 0..len {
        for j in 0..4 {
            msg[3 - j + i * 4] = buff[j + i * 4];
        }
    }
    if mrtk_rtcm::frame::getbitu(&msg, 0, 8) != 0x8b {
        -1
    } else {
        0
    }
}

/// fidelity: decode_nD — GD/QD multi-record raw navigation lane, including the
/// upstream len=0 defect that makes every otherwise valid record ret=-1
fn decode_nd_upper(raw: &mut Raw, sys: i32) -> i32 {
    if !checksum(&raw.buff, raw.len) {
        return -1;
    }
    let siz = u1l(&raw.buff[5..]) as usize;
    if siz == 0 || raw.len < 7 {
        return -1;
    }
    let n = (raw.len - 7) / siz;
    if n == 0 {
        return -1;
    }
    let mut stat = 0;
    for i in 0..n {
        let p = 6 + i * siz;
        let prn = u1l(&raw.buff[p..]) as i32;
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let data = raw.buff[p + 2..].to_vec();
        stat = decode_l1nav(&data, 0, sat, raw);
    }
    stat
}

/// fidelity: decode_nd — gd/qd typed raw navigation lane
fn decode_nd_lower(raw: &mut Raw, sys: i32) -> i32 {
    if !checksum(&raw.buff, raw.len) {
        return -1;
    }
    let prn = u1l(&raw.buff[5..]) as i32;
    let type_ = u1l(&raw.buff[10..]);
    let len = u1l(&raw.buff[11..]) as usize;
    if raw.len != 13 + len * 4 {
        return -1;
    }
    let sat = satno_of(sys, prn);
    if sat == 0 {
        return 0;
    }
    match type_ {
        0 => {
            let data = raw.buff[12..].to_vec();
            decode_l1nav(&data, len, sat, raw)
        }
        1 | 2 => decode_cnav(&raw.buff[12..], len),
        3 => 0,
        _ => 0,
    }
}

/// fidelity: decode_lD — GLONASS raw strings without Hamming/time mark
fn decode_ld_lower(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) {
        return -1;
    }
    let prn = u1l(&raw.buff[5..]) as i32;
    let frq = i1l(&raw.buff[6..]);
    let type_ = u1l(&raw.buff[11..]);
    let len = u1l(&raw.buff[12..]) as usize;
    if raw.len != 14 + len * 4 {
        return -1;
    }
    let sat = satno_of(SYS_GLO, prn);
    if sat == 0 || type_ != 0 {
        return 0;
    }
    let id = ((u4l(&raw.buff[13..]) >> 20) & 0xf) as usize;
    if id < 1 {
        return 0;
    }
    let idx = (sat - 1) as usize;
    for i in 0..4 {
        let nbits = if i < 3 { 25 } else { 2 };
        let shift = if i < 3 { 0 } else { 23 };
        let v = (u4l(&raw.buff[13 + 4 * i..]) >> shift) as u64;
        mrtk_rtcm::frame::setbitu(&mut raw.subfrm[idx][(id - 1) * 10..], i * 25, nbits, v);
    }
    if id != 4 {
        return 0;
    }
    let Some(mut geph) = mrtk_nav::glostr::decode_glostr_eph(&raw.subfrm[idx], raw.time) else {
        return -1;
    };
    if geph.sat != sat {
        return -1;
    }
    geph.frq = frq;
    if !raw.opt.contains("-EPHALL") && geph.iode == raw.nav_geph[(prn - 1) as usize].iode {
        return 0;
    }
    raw.nav_geph[(prn - 1) as usize] = geph;
    raw.ephsat = sat;
    2
}

/// fidelity: decode_WD — SBAS raw navigation message
fn decode_wd(raw: &mut Raw) -> i32 {
    if !checksum(&raw.buff, raw.len) || raw.len < 45 {
        return -1;
    }
    let mut prn = u1l(&raw.buff[5..]) as i32;
    let tow = u4l(&raw.buff[6..]) as i32;
    if !((120..=158).contains(&prn) || (193..=202).contains(&prn)) {
        return 0;
    }
    if (193..=202).contains(&prn) {
        prn -= 10;
    }
    raw.sbs_prn = prn;
    raw.sbs_tow = tow;
    if raw.time.sec == 0 {
        raw.sbs_week = 0;
    } else {
        let (mut week, tow_full) = raw.time.time2gpst();
        let tow_p = tow_full as i32;
        if tow < tow_p - 302400 {
            week += 1;
        } else if tow > tow_p + 302400 {
            week -= 1;
        }
        raw.sbs_week = week;
    }
    raw.sbs_msg.copy_from_slice(&raw.buff[12..41]);
    raw.sbs_msg[28] &= 0xc0;
    3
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
        b"~~" => return decode_rt(raw),
        b"::" if raw.opt.contains("-NOET") => return decode_et(raw),
        b"RD" => return decode_rd(raw),
        b"SI" => return decode_si(raw),
        b"NN" => return decode_nn(raw),
        b"GD" => return decode_nd_upper(raw, SYS_GPS),
        b"QD" => return decode_nd_upper(raw, SYS_QZS),
        b"gd" => return decode_nd_lower(raw, SYS_GPS),
        b"qd" => return decode_nd_lower(raw, SYS_QZS),
        b"ED" | b"cd" | b"id" | b"LD" => return 0,
        b"lD" => return decode_ld_lower(raw),
        b"WD" => return decode_wd(raw),
        b"TC" => return decode_tc(raw),
        b"GA" | b"NA" | b"EA" | b"WA" | b"QA" | b"CA" | b"IA" | b"NU" | b"EU" | b"WU" | b"QU" => {
            return 0;
        }
        b"GE" => return checked_eph(raw, SYS_GPS, 128),
        b"NE" => return decode_ne(raw),
        b"EN" => return checked_eph(raw, SYS_GAL, 150),
        b"WE" => return decode_we(raw),
        b"QE" => return checked_eph(raw, SYS_QZS, 128),
        b"CN" => return checked_eph(raw, SYS_CMP, 133),
        b"IE" => return checked_eph(raw, SYS_IRN, 129),
        b"UO" => return decode_uo(raw),
        b"IO" => return decode_io(raw),
        _ => {}
    }
    let a = id[0];
    let b = id[1];
    if a == b'R' {
        decode_rx_long(raw, b)
    } else if a == b'r' {
        decode_rx_short(raw, b)
    } else if b == b'R' {
        decode_xr_long(raw, a)
    } else if b == b'r' {
        decode_xr_short(raw, a)
    } else if a == b'P' {
        decode_px_long(raw, b)
    } else if a == b'p' {
        decode_px_short(raw, b)
    } else if b == b'P' {
        decode_xp_long(raw, a)
    } else if b == b'p' {
        decode_xp_short(raw, a)
    } else if a == b'D' {
        decode_dx(raw, b)
    } else if b == b'd' {
        decode_xd(raw, a)
    } else if a == b'E' {
        decode_ex(raw, b)
    } else if b == b'E' {
        decode_xe(raw, a)
    } else if a == b'F' {
        decode_fx(raw, b)
    } else {
        0
    }
}

fn clearbuff(raw: &mut Raw) {
    raw.buff[..5].fill(0);
    raw.len = 0;
    raw.nbyte = 0;
}

/// fidelity: endfile — flush any complete buffered JAVAD measurement slots at
/// EOF. An empty flush is upstream's -2 EOF return.
fn endfile(raw: &mut Raw) -> i32 {
    if flushobuf(raw) == 0 {
        return -2;
    }
    raw.javad.obuf.n = 0;
    1
}

/// fidelity: input_javadf — frame-oriented file input. EOF and short frame
/// reads flush the observation buffer through endfile rather than simply
/// reporting EOF; upstream's optional raw->flag startfile hook is not exposed
/// because the normal initialized raw state already has the same empty tod/obuf
/// state used by default.
pub fn input_javadf<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    if raw.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return endfile(raw);
            }
            let mut win = [
                raw.buff[0],
                raw.buff[1],
                raw.buff[2],
                raw.buff[3],
                raw.buff[4],
            ];
            let hit = sync_javad(&mut win, data[0]);
            raw.buff[..5].copy_from_slice(&win);
            if hit {
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    let len = decodelen(&raw.buff[2..]);
    if len == 0 || len > MAXRAWLEN - 5 {
        clearbuff(raw);
        return -1;
    }
    raw.len = len + 5;
    raw.nbyte = 5;
    if reader.read_exact(&mut raw.buff[5..raw.len]).is_err() {
        return endfile(raw);
    }
    let stat = decode_javad(raw);
    clearbuff(raw);
    stat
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
