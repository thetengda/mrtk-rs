//! fidelity: mrtk_rcv_ublox.c — UBX frame sync/checksum, RXM-RAW/RAWX/TRK
//! observations, RXM-SFRB plus RXM/TRK-SFRBX multi-GNSS navigation, NAV
//! receiver time, RXM-QZSSL6 decode + L6 routing, and shared input_raw dispatch.

use crate::sbf::Raw;
use mrtk_rtcm::msm::{
    code2freq_idx_plan, code2freq_plan, satno_of, CLIGHT, CODE_L1B, CODE_L1C, CODE_L1P, CODE_L1X,
    CODE_L1Z, CODE_L2C, CODE_L2I, CODE_L2L, CODE_L2S, CODE_L5P, CODE_L5Q, CODE_L6B, CODE_L6I,
    CODE_L7I, CODE_L7Q, LLI_HALFC, LLI_HALFS, LLI_SLIP, NEXOBS, NFREQ, SYS_CMP, SYS_GAL, SYS_GLO,
    SYS_GPS, SYS_QZS, SYS_SBS,
};

pub const UBXSYNC1: u8 = 0xB5;
pub const UBXSYNC2: u8 = 0x62;
pub const ID_RXMRAW: u16 = 0x0210;
pub const ID_RXMRAWX: u16 = 0x0215;
pub const ID_RXMSFRB: u16 = 0x0211;
pub const ID_RXMSFRBX: u16 = 0x0213;
pub const ID_NAVSOL: u16 = 0x0106;
pub const ID_NAVTIME: u16 = 0x0120;
pub const ID_TRKMEAS: u16 = 0x0310;
pub const ID_TRKD5: u16 = 0x030A;
pub const ID_TRKSFRBX: u16 = 0x030F;
pub const ID_RXMQZSSL6: u16 = 0x0273;
pub const MAXRAWLEN: usize = 16384;
const FREQ1: f64 = 1.57542e9;

#[derive(Default)]
pub struct UbxInput {
    pub opt: String,
    /// fidelity: raw_t observation/navigation/correction state shared with
    /// upstream input_ubx. Frame assembly also uses this shared Raw state so
    /// STRFMT_UBX can participate in input_raw.
    pub raw: Raw,
}

fn sync_ubx(buff: &mut [u8], data: u8) -> bool {
    buff[0] = buff[1];
    buff[1] = data;
    buff[0] == UBXSYNC1 && buff[1] == UBXSYNC2
}

/// fidelity: checksum — Fletcher-8 over bytes 2..len-2
pub fn checksum(buff: &[u8], len: usize) -> bool {
    let mut cka = 0u8;
    let mut ckb = 0u8;
    for i in 2..len - 2 {
        cka = cka.wrapping_add(buff[i]);
        ckb = ckb.wrapping_add(cka);
    }
    cka == buff[len - 2] && ckb == buff[len - 1]
}

fn u1(p: &[u8]) -> u8 {
    p[0]
}
fn i1(p: &[u8]) -> i8 {
    p[0] as i8
}
fn u2l(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}
fn u4l(p: &[u8]) -> u32 {
    u32::from_le_bytes(p[..4].try_into().unwrap())
}
fn i4l(p: &[u8]) -> i32 {
    i32::from_le_bytes(p[..4].try_into().unwrap())
}
fn i8l(p: &[u8]) -> i64 {
    i64::from_le_bytes(p[..8].try_into().unwrap())
}
fn r4l(p: &[u8]) -> f32 {
    f32::from_le_bytes(p[..4].try_into().unwrap())
}
fn r8l(p: &[u8]) -> f64 {
    f64::from_le_bytes(p[..8].try_into().unwrap())
}

fn parse_f64_option(opt: &str, key: &str) -> f64 {
    opt.find(key)
        .and_then(|p| opt[p + key.len()..].split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0)
}

/// fidelity: decode_rxmraw — legacy GPS/SBAS raw measurement block (id 0210)
pub fn decode_rxmraw(inp: &mut Raw) -> i32 {
    if inp.len < 12 {
        return -1;
    }
    let base = 6usize;
    let nsat = u1(&inp.buff[base + 6..]) as usize;
    if inp.len < 12 + 24 * nsat {
        return -1;
    }
    let tow = u4l(&inp.buff[base..]) as f64;
    let week = u2l(&inp.buff[base + 4..]) as i32;
    let mut time = mrtk_core::time::Gtime::gpst(week, tow * 0.001);
    if week == 0 {
        return 0;
    }
    let tadj = parse_f64_option(&inp.opt, "-TADJ=");
    let mut toff = 0.0;
    if tadj > 0.0 {
        let tn = time.tow() / tadj;
        toff = (tn - (tn + 0.5).floor()) * tadj;
        time = time.timeadd(-toff);
    }
    let tt = time.timediff(&inp.time);
    let invcp = inp.opt.contains("-INVCP");
    let mut n = 0usize;
    for i in 0..nsat {
        if n >= inp.obs.data.len() {
            break;
        }
        let p = base + 8 + i * 24;
        let mut l = r8l(&inp.buff[p..]) - toff * FREQ1;
        let pr = r8l(&inp.buff[p + 8..]) - toff * CLIGHT;
        let d = r4l(&inp.buff[p + 16..]) as f64;
        let prn = u1(&inp.buff[p + 20..]) as i32;
        let snr = mrtk_rtcm::msm::obsd_snr_u16(i1(&inp.buff[p + 22..]) as f64);
        let lli = u1(&inp.buff[p + 23..]);
        if invcp {
            l = -l;
        }
        let sys = if prn >= 120 { SYS_SBS } else { SYS_GPS };
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let si = (sat - 1) as usize;
        if lli & 1 != 0 || tt < 1.0 || 10.0 < tt {
            inp.lockt[si][0] = 0.0;
        } else {
            inp.lockt[si][0] += tt;
        }
        let e = &mut inp.obs.data[n];
        e.time = time;
        e.sat = sat;
        e.rcv = 0;
        e.l[0] = l;
        e.p[0] = pr;
        e.d[0] = mrtk_rtcm::msm::obsd_doppler(d);
        e.snr[0] = snr;
        e.lli[0] = lli;
        e.code[0] = CODE_L1C;
        for j in 1..NFREQ + NEXOBS {
            e.l[j] = 0.0;
            e.p[j] = 0.0;
            e.d[j] = 0.0;
            e.snr[j] = 0;
            e.lli[j] = 0;
            e.code[j] = 0;
        }
        n += 1;
    }
    inp.time = time;
    inp.obs.n = n;
    1
}

fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u32) {
    for i in 0..len {
        let bit = (data >> (len - 1 - i)) & 1;
        let idx = (pos + i) / 8;
        let shift = 7 - (pos + i) % 8;
        if bit != 0 {
            buff[idx] |= 1 << shift;
        } else {
            buff[idx] &= !(1 << shift);
        }
    }
}

fn getbitu(buff: &[u8], pos: usize, len: usize) -> u32 {
    let mut bits = 0u32;
    for i in pos..pos + len {
        bits = (bits << 1) | (((buff[i / 8] >> (7 - i % 8)) & 1) as u32);
    }
    bits
}

fn parse_i32_option(opt: &str, key: &str) -> i32 {
    opt.find(key)
        .and_then(|p| opt[p + key.len()..].split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

fn ubx_sys(gnss: u8) -> i32 {
    match gnss {
        0 => SYS_GPS,
        1 => SYS_SBS,
        2 => SYS_GAL,
        3 => SYS_CMP,
        5 => SYS_QZS,
        6 => SYS_GLO,
        _ => 0,
    }
}

/// fidelity: ubx_sig — UBX sigId to canonical observation code
fn ubx_sig(sys: i32, sigid: u8) -> u8 {
    match sys {
        x if x == SYS_GPS => match sigid {
            0 => CODE_L1C,
            3 => CODE_L2L,
            4 => CODE_L2S,
            7 => CODE_L5Q,
            _ => 0,
        },
        x if x == SYS_GLO => match sigid {
            0 => CODE_L1C,
            2 => CODE_L2C,
            _ => 0,
        },
        x if x == SYS_GAL => match sigid {
            0 => CODE_L1C,
            1 => CODE_L1B,
            4 => CODE_L5Q,
            5 => CODE_L7I,
            6 => CODE_L7Q,
            8 => CODE_L6B,
            _ => 0,
        },
        x if x == SYS_QZS => match sigid {
            0 => CODE_L1C,
            1 => CODE_L1Z,
            4 => CODE_L2S,
            5 => CODE_L2L,
            9 => CODE_L5Q,
            _ => 0,
        },
        x if x == SYS_CMP => match sigid {
            0 | 1 => CODE_L2I,
            2 | 3 => CODE_L7I,
            4 => CODE_L6I,
            5 => CODE_L1P,
            7 => CODE_L5P,
            _ => 0,
        },
        x if x == SYS_SBS && sigid == 0 => CODE_L1C,
        _ => 0,
    }
}

/// fidelity: sig_idx — UBX receiver-specific extended-slot collision policy
fn sig_idx(sys: i32, code: u8, plan: &mrtk_rtcm::msm::SigPlan) -> i32 {
    let idx = code2freq_idx_plan(sys, code, plan);
    if sys == SYS_GPS && code == CODE_L2S {
        return if NEXOBS < 1 { -1 } else { NFREQ as i32 };
    }
    if sys == SYS_GAL {
        if code == CODE_L1B {
            return if NEXOBS < 1 { -1 } else { NFREQ as i32 };
        }
        if code == CODE_L7I {
            return if NEXOBS < 2 { -1 } else { NFREQ as i32 + 1 };
        }
    }
    if sys == SYS_QZS {
        if code == CODE_L2S {
            return if NEXOBS < 1 { -1 } else { NFREQ as i32 };
        }
        if code == CODE_L1Z {
            return if NEXOBS < 2 { -1 } else { NFREQ as i32 + 1 };
        }
    }
    if idx < NFREQ as i32 {
        idx
    } else {
        -1
    }
}

/// fidelity: decode_rxmrawx — multi-GNSS raw measurement block (id 0215)
pub fn decode_rxmrawx(inp: &mut Raw) -> i32 {
    if inp.len < 24 {
        return -1;
    }
    let base = 6usize;
    let nmeas = u1(&inp.buff[base + 11..]) as usize;
    if inp.len < 24 + 32 * nmeas {
        return -1;
    }
    let tow = r8l(&inp.buff[base..]);
    let week = u2l(&inp.buff[base + 8..]) as i32;
    let ver = u1(&inp.buff[base + 13..]);
    if week == 0 {
        return 0;
    }
    let mut time = mrtk_core::time::Gtime::gpst(week, tow);
    let tadj = parse_f64_option(&inp.opt, "-TADJ=");
    let std_slip = parse_i32_option(&inp.opt, "-STD_SLIP=");
    let mut toff = 0.0;
    if tadj > 0.0 {
        let tn = time.tow() / tadj;
        toff = (tn - (tn + 0.5).floor()) * tadj;
        time = time.timeadd(-toff);
    }
    let mut n = 0usize;
    for i in 0..nmeas {
        if n >= inp.obs.data.len() {
            break;
        }
        let p = base + 16 + i * 32;
        let mut pr = r8l(&inp.buff[p..]);
        let mut l = r8l(&inp.buff[p + 8..]);
        let d = r4l(&inp.buff[p + 16..]) as f64;
        let gnss = u1(&inp.buff[p + 20..]);
        let svid = u1(&inp.buff[p + 21..]);
        let sigid = u1(&inp.buff[p + 22..]);
        let frqid = u1(&inp.buff[p + 23..]);
        let lockt = u2l(&inp.buff[p + 24..]);
        let cn0 = u1(&inp.buff[p + 26..]);
        let cpstd = u1(&inp.buff[p + 28..]) & 15;
        let tstat = u1(&inp.buff[p + 30..]);
        if tstat & 1 == 0 {
            pr = 0.0;
        }
        if tstat & 2 == 0 || l == -0.5 || cpstd > 14 {
            l = 0.0;
        }
        let sys = ubx_sys(gnss);
        if sys == 0 {
            continue;
        }
        let prn = svid as i32 + if sys == SYS_QZS { 192 } else { 0 };
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        if sys == SYS_GLO && inp.glo_fcn[(prn - 1) as usize] == 0 {
            inp.glo_fcn[(prn - 1) as usize] = (frqid as i32 - 7 + 8) as u8;
        }
        let code = if ver >= 1 {
            ubx_sig(sys, sigid)
        } else if sys == SYS_CMP {
            CODE_L2I
        } else if sys == SYS_GAL {
            CODE_L1X
        } else {
            CODE_L1C
        };
        let idx = sig_idx(sys, code, &inp.sigplan);
        if idx < 0 {
            continue;
        }
        let idx = idx as usize;
        if toff != 0.0 {
            if pr != 0.0 {
                pr -= toff * CLIGHT;
            }
            if l != 0.0 {
                l -= toff * code2freq_plan(sys, code, frqid as i32 - 7, &inp.sigplan);
            }
        }
        if sys == SYS_CMP && (prn <= 5 || prn >= 59) && l != 0.0 {
            l += 0.5;
        }
        let halfv = tstat & 4 != 0;
        let halfc = if tstat & 8 != 0 { 1u8 } else { 0u8 };
        let si = (sat - 1) as usize;
        let slip = lockt == 0
            || lockt as f64 * 1e-3 < inp.lockt[si][idx]
            || halfc != inp.halfc[si][idx]
            || (std_slip != 0 && cpstd as i32 >= std_slip);
        inp.lockt[si][idx] = lockt as f64 * 1e-3;
        inp.halfc[si][idx] = halfc;
        let lli = (if slip { LLI_SLIP } else { 0 })
            | (if !halfv { LLI_HALFC } else { 0 })
            | (if halfc != 0 { LLI_HALFS } else { 0 });
        let mut j = 0usize;
        while j < n {
            if inp.obs.data[j].sat == sat {
                break;
            }
            j += 1;
        }
        if j >= n {
            let e = &mut inp.obs.data[n];
            e.time = time;
            e.sat = sat;
            e.rcv = 0;
            for k in 0..NFREQ + NEXOBS {
                e.l[k] = 0.0;
                e.p[k] = 0.0;
                e.d[k] = 0.0;
                e.snr[k] = 0;
                e.lli[k] = 0;
                e.code[k] = 0;
            }
            n += 1;
        }
        let e = &mut inp.obs.data[j];
        e.l[idx] = l;
        e.p[idx] = pr;
        e.d[idx] = mrtk_rtcm::msm::obsd_doppler(d);
        e.snr[idx] = mrtk_rtcm::msm::obsd_snr_u16(cn0 as f64);
        e.lli[idx] = lli;
        e.code[idx] = code;
    }
    inp.time = time;
    inp.obs.n = n;
    1
}

/// fidelity: decode_rxmsfrb — legacy GPS/SBAS subframe buffer (id 0211)
pub fn decode_rxmsfrb(inp: &mut Raw) -> i32 {
    if inp.len < 42 {
        return -1;
    }
    let base = 6usize;
    let prn = u1(&inp.buff[base + 1..]) as i32;
    let sys = if prn >= 120 { SYS_SBS } else { SYS_GPS };
    let sat = satno_of(sys, prn);
    if sat == 0 {
        return -1;
    }
    if sys == SYS_GPS {
        let mut buff = [0u8; 30];
        for i in 0..10 {
            setbitu(&mut buff, 24 * i, 24, u4l(&inp.buff[base + 2 + i * 4..]));
        }
        let id = getbitu(&buff, 43, 3) as usize;
        if (1..=5).contains(&id) {
            let idx = (sat - 1) as usize;
            inp.subfrm[idx][(id - 1) * 30..id * 30].copy_from_slice(&buff);
            if id == 3 {
                return crate::sbf::decode_eph(inp, sat);
            }
            if id == 4 {
                return crate::sbf::decode_ionutc_lnav(inp, sat, SYS_GPS);
            }
        }
    } else {
        let mut words = [0u32; 10];
        for (i, w) in words.iter_mut().enumerate() {
            *w = u4l(&inp.buff[base + 2 + i * 4..]);
        }
        let Some(msg) = mrtk_nav::sbas::sbsdecodemsg(inp.time, prn, &words) else {
            return 0;
        };
        inp.sbs_week = msg.week;
        inp.sbs_tow = msg.tow;
        inp.sbs_prn = msg.prn;
        inp.sbs_band = msg.band as i32;
        inp.sbs_msg = msg.msg;
        return 3;
    }
    0
}

/// fidelity: decode_navsol — NAV-SOL receiver time update when fix/flags valid
pub fn decode_navsol(inp: &mut Raw) -> i32 {
    let base = 6usize;
    if inp.len < base + 12 {
        return -1;
    }
    let itow = u4l(&inp.buff[base..]) as f64;
    let ftow = i4l(&inp.buff[base + 4..]) as f64;
    let week = u2l(&inp.buff[base + 8..]) as i32;
    if u1(&inp.buff[base + 11..]) & 0x0C == 0x0C {
        inp.time = mrtk_core::time::Gtime::gpst(week, itow * 1e-3 + ftow * 1e-9);
    }
    0
}

/// fidelity: decode_navtime — NAV-TIMEGPS receiver time update when tow/week valid
pub fn decode_navtime(inp: &mut Raw) -> i32 {
    let base = 6usize;
    if inp.len < base + 12 {
        return -1;
    }
    let itow = u4l(&inp.buff[base..]) as f64;
    let ftow = i4l(&inp.buff[base + 4..]) as f64;
    let week = u2l(&inp.buff[base + 8..]) as i32;
    if u1(&inp.buff[base + 11..]) & 0x03 == 0x03 {
        inp.time = mrtk_core::time::Gtime::gpst(week, itow * 1e-3 + ftow * 1e-9);
    }
    0
}

/// fidelity: decode_trkmeas — unofficial trace measurement block (id 0310).
/// The upstream static ADR history is debug-print state only and has no
/// behavioral effect, so it is intentionally not reproduced.
pub fn decode_trkmeas(inp: &mut Raw) -> i32 {
    if inp.time.sec == 0 {
        return 0;
    }
    if inp.len < 10 {
        return -1;
    }
    let nch = u1(&inp.buff[8..]) as usize;
    if inp.len < 112 + nch * 56 {
        return -1;
    }
    const P2_32: f64 = 2.328306436538696e-10;
    const P2_10: f64 = 1.0 / 1024.0;
    let mut tr = -1.0;
    for i in 0..nch {
        let p = 110 + i * 56;
        if p + 56 > inp.buff.len() {
            break;
        }
        if u1(&inp.buff[p + 1..]) < 4 || ubx_sys(u1(&inp.buff[p + 4..])) != SYS_GPS {
            continue;
        }
        let t = i8l(&inp.buff[p + 24..]) as f64 * P2_32 / 1000.0;
        if t > tr {
            tr = t;
        }
    }
    if tr < 0.0 {
        return 0;
    }
    tr = ((tr + 0.08) / 0.1 + 0.5).floor() * 0.1;
    let (mut week, tnow) = inp.time.time2gpst();
    if tr < tnow - 302400.0 {
        week += 1;
    } else if tr > tnow + 302400.0 {
        week -= 1;
    }
    let time = mrtk_core::time::Gtime::gpst(week, tr);
    let utc_gpst = time.gpst2utc().timediff(&time);
    let mut n = 0usize;
    for i in 0..nch {
        if n >= inp.obs.data.len() {
            break;
        }
        let p = 110 + i * 56;
        let qi = u1(&inp.buff[p + 1..]);
        if !(4..=7).contains(&qi) {
            continue;
        }
        let sys = ubx_sys(u1(&inp.buff[p + 4..]));
        if sys == 0 {
            continue;
        }
        let prn = u1(&inp.buff[p + 5..]) as i32 + if sys == SYS_QZS { 192 } else { 0 };
        let sat = satno_of(sys, prn);
        if sat == 0 {
            continue;
        }
        let mut ts = i8l(&inp.buff[p + 24..]) as f64 * P2_32 / 1000.0;
        if sys == SYS_CMP {
            ts += 14.0;
        } else if sys == SYS_GLO {
            ts -= 10800.0 + utc_gpst;
        }
        let mut tau = tr - ts;
        if tau < -302400.0 {
            tau += 604800.0;
        } else if tau > 302400.0 {
            tau -= 604800.0;
        }
        let flag = u1(&inp.buff[p + 8..]);
        let lock2 = u1(&inp.buff[p + 17..]);
        let snr = u2l(&inp.buff[p + 20..]) as f64 / 256.0;
        let adr =
            i8l(&inp.buff[p + 32..]) as f64 * P2_32 + if flag & 0x40 != 0 { 0.5 } else { 0.0 };
        let dop = i4l(&inp.buff[p + 40..]) as f64 * P2_10 * 10.0;
        let si = (sat - 1) as usize;
        if lock2 == 0 || (lock2 as f64) < inp.lockt[si][0] {
            inp.lockt[si][1] = 1.0;
        }
        inp.lockt[si][0] = lock2 as f64;
        if flag & 0x20 == 0 {
            continue;
        }
        let mut lli = if inp.lockt[si][1] > 0.0 { 1 } else { 0 };
        if sys == SYS_SBS {
            if lock2 <= 142 {
                lli |= 2;
            }
        } else if flag & 0x80 == 0 {
            lli |= 2;
        }
        inp.lockt[si][1] = 0.0;
        let e = &mut inp.obs.data[n];
        e.time = time;
        e.sat = sat;
        e.p[0] = tau * CLIGHT;
        e.l[0] = -adr;
        e.d[0] = (dop as f32) as f64;
        e.snr[0] = mrtk_rtcm::msm::obsd_snr_u16(snr);
        e.code[0] = if sys == SYS_CMP { CODE_L2I } else { CODE_L1C };
        e.lli[0] = lli;
        for j in 1..NFREQ + NEXOBS {
            e.l[j] = 0.0;
            e.p[j] = 0.0;
            e.d[j] = 0.0;
            e.snr[j] = 0;
            e.lli[j] = 0;
            e.code[j] = 0;
        }
        n += 1;
    }
    if n == 0 {
        return 0;
    }
    inp.time = time;
    inp.obs.n = n;
    1
}

/// fidelity: decode_trkd5 — unofficial D5 trace measurement block (id 030A).
/// Preserves the upstream first-valid-record time-tag loop, including its
/// early break; the static ADR debug history is not behavioral and is omitted.
pub fn decode_trkd5(inp: &mut Raw) -> i32 {
    if inp.time.sec == 0 {
        return 0;
    }
    const P2_32: f64 = 2.328306436538696e-10;
    const P2_10: f64 = 1.0 / 1024.0;
    let type_ = u1(&inp.buff[6..]);
    let (off, rec_len) = match type_ {
        3 => (86usize, 56usize),
        6 => (86, 64),
        _ => (78, 56),
    };
    let utc_gpst0 = inp.time.gpst2utc().timediff(&inp.time);
    let mut tr = -1.0;
    let mut p = off;
    while p < inp.len.saturating_sub(2) && p + rec_len <= inp.buff.len() {
        let qi = u1(&inp.buff[p + 41..]) & 7;
        if (4..=7).contains(&qi) {
            let mut t = i8l(&inp.buff[p..]) as f64 * P2_32 / 1000.0;
            if ubx_sys(u1(&inp.buff[p + 56..])) == SYS_GLO {
                t -= 10800.0 + utc_gpst0;
            }
            if t > tr {
                tr = t;
                break;
            }
        }
        p += rec_len;
    }
    if tr < 0.0 {
        return 0;
    }
    tr = ((tr + 0.08) / 0.1 + 0.5).floor() * 0.1;
    let (mut week, tnow) = inp.time.time2gpst();
    if tr < tnow - 302400.0 {
        week += 1;
    } else if tr > tnow + 302400.0 {
        week -= 1;
    }
    let time = mrtk_core::time::Gtime::gpst(week, tr);
    let mut n = 0usize;
    p = off;
    while p < inp.len.saturating_sub(2) && p + rec_len <= inp.buff.len() {
        if n >= inp.obs.data.len() {
            break;
        }
        let qi = u1(&inp.buff[p + 41..]) & 7;
        if !(4..=7).contains(&qi) {
            p += rec_len;
            continue;
        }
        let (sys, prn) = if type_ == 6 {
            let sys = ubx_sys(u1(&inp.buff[p + 56..]));
            if sys == 0 {
                p += rec_len;
                continue;
            }
            (
                sys,
                u1(&inp.buff[p + 57..]) as i32 + if sys == SYS_QZS { 192 } else { 0 },
            )
        } else {
            let prn = u1(&inp.buff[p + 34..]) as i32;
            (if prn < 120 { SYS_GPS } else { SYS_SBS }, prn)
        };
        let sat = satno_of(sys, prn);
        if sat == 0 {
            p += rec_len;
            continue;
        }
        let mut ts = i8l(&inp.buff[p..]) as f64 * P2_32 / 1000.0;
        if sys == SYS_GLO {
            ts -= 10800.0 + utc_gpst0;
        }
        let mut tau = tr - ts;
        if tau < -302400.0 {
            tau += 604800.0;
        } else if tau > 302400.0 {
            tau -= 604800.0;
        }
        let flag = u1(&inp.buff[p + 54..]);
        let adr = if qi < 6 {
            0.0
        } else {
            i8l(&inp.buff[p + 8..]) as f64 * P2_32 + if flag & 0x01 != 0 { 0.5 } else { 0.0 }
        };
        let dop = i4l(&inp.buff[p + 16..]) as f64 * P2_10 / 4.0;
        let snr = u2l(&inp.buff[p + 32..]) as f64 / 256.0;
        let si = (sat - 1) as usize;
        if snr <= 10.0 {
            inp.lockt[si][1] = 1.0;
        }
        if flag & 0x08 != 0 {
            let lli = if inp.lockt[si][1] > 0.0 { 1 } else { 0 };
            inp.lockt[si][1] = 0.0;
            let e = &mut inp.obs.data[n];
            e.time = time;
            e.sat = sat;
            e.p[0] = tau * CLIGHT;
            e.l[0] = -adr;
            e.d[0] = (dop as f32) as f64;
            e.snr[0] = mrtk_rtcm::msm::obsd_snr_u16(snr);
            e.code[0] = if sys == SYS_CMP { CODE_L2I } else { CODE_L1C };
            e.lli[0] = lli;
            for j in 1..NFREQ + NEXOBS {
                e.l[j] = 0.0;
                e.p[j] = 0.0;
                e.d[j] = 0.0;
                e.snr[j] = 0;
                e.lli[j] = 0;
                e.code[j] = 0;
            }
            n += 1;
        }
        p += rec_len;
    }
    if n == 0 {
        return 0;
    }
    inp.time = time;
    inp.obs.n = n;
    1
}

/// fidelity: decode_nav — GPS/QZSS LNAV words in RXM/TRK-SFRBX payloads.
/// Unlike legacy RXM-SFRB, each 24-bit navigation word is recovered by
/// shifting the receiver's 32-bit lane right by six padding bits.
fn decode_sfrbx_nav(inp: &mut Raw, sat: i32, off: usize) -> i32 {
    if inp.len < 48 + off {
        return -1;
    }
    let base = 6 + off;
    if u4l(&inp.buff[base..]) >> 24 == 0x8B {
        return 0;
    }
    let mut buff = [0u8; 30];
    for i in 0..10 {
        setbitu(&mut buff, 24 * i, 24, u4l(&inp.buff[base + i * 4..]) >> 6);
    }
    let id = getbitu(&buff, 43, 3) as usize;
    if !(1..=5).contains(&id) {
        return -1;
    }
    let idx = (sat - 1) as usize;
    inp.subfrm[idx][(id - 1) * 30..id * 30].copy_from_slice(&buff);
    if id == 3 {
        return crate::sbf::decode_eph(inp, sat);
    }
    if id == 4 || id == 5 {
        let sys = if (96..=105).contains(&sat) {
            SYS_QZS
        } else {
            SYS_GPS
        };
        let ret = crate::sbf::decode_ionutc_lnav(inp, sat, sys);
        inp.subfrm[idx][(id - 1) * 30..id * 30].fill(0);
        return ret;
    }
    0
}

/// fidelity: decode_enav — Galileo I/NAV even/odd page assembly in
/// RXM/TRK-SFRBX. The receiver lane stores 112 even-page bits plus 16 odd-page
/// bits per word type after the upstream CRC-24Q witness check.
fn decode_sfrbx_enav(inp: &mut Raw, sat: i32, off: usize) -> i32 {
    if inp.len < 40 + off {
        return -1;
    }
    let base = 6 + off;
    let mut buff = [0u8; 32];
    for i in 0..8 {
        setbitu(&mut buff, 32 * i, 32, u4l(&inp.buff[base + i * 4..]));
    }
    let part1 = getbitu(&buff, 0, 1);
    let page1 = getbitu(&buff, 1, 1);
    let part2 = getbitu(&buff, 128, 1);
    let page2 = getbitu(&buff, 129, 1);
    if part1 != 0 || part2 != 1 {
        return -1;
    }
    if page1 == 1 || page2 == 1 {
        return 0;
    }
    let mut crc_buff = [0u8; 26];
    for i in 0..15 {
        let v = getbitu(&buff, i * 8, 8);
        setbitu(&mut crc_buff, 4 + i * 8, 8, v);
    }
    for i in 0..11 {
        let v = getbitu(&buff, i * 8 + 128, 8);
        setbitu(&mut crc_buff, 118 + i * 8, 8, v);
    }
    if mrtk_nav::b2b::b2b_crc24q(&crc_buff, 25 * 8) != getbitu(&buff, 128 + 82, 24) {
        return -1;
    }
    let type_ = getbitu(&buff, 2, 6) as usize;
    if type_ > 6 {
        return 0;
    }
    let idx = (sat - 1) as usize;
    for i in 0..14 {
        inp.subfrm[idx][type_ * 16 + i] = getbitu(&buff, 2 + i * 8, 8) as u8;
    }
    for i in 14..16 {
        inp.subfrm[idx][type_ * 16 + i] = getbitu(&buff, 130 + (i - 14) * 8, 8) as u8;
    }
    if type_ != 5 {
        return 0;
    }
    let Some((mut eph, ion, mut utc)) = mrtk_nav::galinav::decode_gal_inav(&inp.subfrm[idx]) else {
        return 0;
    };
    if eph.sat != sat {
        return -1;
    }
    eph.code |= (1 << 0) | (1 << 2);
    mrtk_nav::galinav::adj_utcweek(inp.time, &mut utc);
    inp.ion_gal = ion;
    inp.utc_gal = utc;
    let eidx = idx;
    if !inp.opt.contains("-EPHALL") {
        let old = &inp.nav_eph[eidx];
        if eph.iode == old.iode
            && eph.toe.timediff(&old.toe) == 0.0
            && eph.toc.timediff(&old.toc) == 0.0
        {
            return 0;
        }
    }
    inp.nav_eph[eidx] = eph;
    inp.ephsat = sat;
    inp.ephset = 0;
    2
}

/// fidelity: decode_cnav — BDS D1/D2 subframe assembly in RXM/TRK-SFRBX.
fn decode_sfrbx_cnav(inp: &mut Raw, sat: i32, off: usize) -> i32 {
    if inp.len < 48 + off {
        return -1;
    }
    let base = 6 + off;
    let mut buff = [0u8; 38];
    for i in 0..10 {
        setbitu(&mut buff, 30 * i, 30, u4l(&inp.buff[base + i * 4..]));
    }
    let id = getbitu(&buff, 15, 3) as usize;
    if !(1..=5).contains(&id) {
        return -1;
    }
    let prn = sat - 105;
    let idx = (sat - 1) as usize;
    let eph = if (6..=58).contains(&prn) {
        inp.subfrm[idx][(id - 1) * 38..id * 38].copy_from_slice(&buff);
        if id == 3 {
            mrtk_nav::bdsraw::decode_bds_d1_eph(&inp.subfrm[idx])
        } else if id == 5 {
            let Some(ion) = mrtk_nav::bdsraw::decode_bds_d1_ion(&inp.subfrm[idx]) else {
                return 0;
            };
            let Some(utc) = mrtk_nav::bdsraw::decode_bds_d1_utc(&inp.subfrm[idx]) else {
                return 0;
            };
            inp.ion_cmp = ion;
            inp.utc_cmp = utc;
            return 9;
        } else {
            return 0;
        }
    } else {
        let pgn = getbitu(&buff, 42, 4) as usize;
        if id == 1 && (1..=10).contains(&pgn) {
            inp.subfrm[idx][(pgn - 1) * 38..pgn * 38].copy_from_slice(&buff);
            if pgn != 10 {
                return 0;
            }
            mrtk_nav::bdsraw::decode_bds_d2_eph(&inp.subfrm[idx])
        } else if id == 5 && pgn == 102 {
            /* upstream defect: pgn above is only 4 bits, so it can never equal
             * 102; the C copy would also exceed raw_t.subfrm's 380 bytes if it
             * were reachable. Mirror the resulting no-event behavior exactly. */
            return 0;
        } else {
            return 0;
        }
    };
    let Some(mut eph) = eph else {
        return 0;
    };
    if !inp.opt.contains("-EPHALL") {
        let old = &inp.nav_eph[idx];
        if eph.toe.timediff(&old.toe) == 0.0 {
            return 0;
        }
    }
    eph.sat = sat;
    inp.nav_eph[idx] = eph;
    inp.ephsat = sat;
    inp.ephset = 0;
    2
}

/// fidelity: decode_gnav — GLONASS 85-bit strings in RXM/TRK-SFRBX, including
/// byte-swapped 32-bit lanes, Hamming validation, frame-id flush and slot copy.
fn decode_sfrbx_gnav(inp: &mut Raw, sat: i32, off: usize, frq: u8) -> i32 {
    if inp.len < 24 + off {
        return -1;
    }
    let base = 6 + off;
    let prn = sat - 32;
    let mut buff = [0u8; 16];
    for i in 0..4 {
        for j in 0..4 {
            buff[i * 4 + j] = inp.buff[base + i * 4 + (3 - j)];
        }
    }
    if !mrtk_nav::glostr::test_glostr(&buff) {
        return -1;
    }
    let m = getbitu(&buff, 1, 4) as usize;
    if !(1..=15).contains(&m) {
        return -1;
    }
    let idx = (sat - 1) as usize;
    if inp.subfrm[idx][150] != buff[12] || inp.subfrm[idx][151] != buff[13] {
        for slot in 0..4 {
            inp.subfrm[idx][slot * 10..slot * 10 + 10].fill(0);
        }
        inp.subfrm[idx][150] = buff[12];
        inp.subfrm[idx][151] = buff[13];
    }
    inp.subfrm[idx][(m - 1) * 10..m * 10].copy_from_slice(&buff[..10]);
    if m == 4 {
        let subframe = inp.subfrm[idx];
        let Some(mut geph) = mrtk_nav::glostr::decode_glostr_eph(&subframe, inp.time) else {
            return 0;
        };
        if geph.sat != sat {
            return 0;
        }
        geph.frq = frq as i32 - 7;
        if !inp.opt.contains("-EPHALL") {
            let old = &inp.nav_geph[(prn - 1) as usize];
            if geph.iode == old.iode {
                return 0;
            }
        }
        inp.nav_geph[(prn - 1) as usize] = geph;
        inp.ephsat = sat;
        inp.ephset = 0;
        return 2;
    }
    if m == 5 {
        let subframe = inp.subfrm[idx];
        let Some(utc_glo) = mrtk_nav::glostr::decode_glostr_utc(&subframe) else {
            return 0;
        };
        inp.utc_glo = utc_glo;
        return 9;
    }
    0
}

/// fidelity: decode_snav — SBAS 8×32-bit message lane in RXM/TRK-SFRBX.
fn decode_sfrbx_snav(inp: &mut Raw, prn: i32, off: usize) -> i32 {
    if inp.len < 40 + off {
        return -1;
    }
    let base = 6 + off;
    let (week, towf) = inp.time.timeadd(-1.0).time2gpst();
    inp.sbs_prn = prn;
    inp.sbs_tow = towf as i32;
    inp.sbs_week = week;
    let mut buff = [0u8; 32];
    for i in 0..8 {
        setbitu(&mut buff, 32 * i, 32, u4l(&inp.buff[base + i * 4..]));
    }
    inp.sbs_msg.copy_from_slice(&buff[..29]);
    inp.sbs_msg[28] &= 0xC0;
    3
}

/// fidelity: decode_rxmsfrbx/decode_trksfrbx dispatch. GPS/QZSS/SBAS,
/// Galileo, BDS D1/D2 and GLONASS navigation lanes are implemented.
fn decode_sfrbx(inp: &mut Raw, trk: bool) -> i32 {
    let base = 6usize;
    let (gnss_pos, sv_pos, frq_pos, off) = if trk {
        (1, 2, 4, 13usize)
    } else {
        (0, 1, 3, 8usize)
    };
    let mut sys = ubx_sys(u1(&inp.buff[base + gnss_pos..]));
    if sys == 0 {
        return -1;
    }
    let mut prn = u1(&inp.buff[base + sv_pos..]) as i32 + if sys == SYS_QZS { 192 } else { 0 };
    let sat = satno_of(sys, prn);
    if sat == 0 {
        if !trk && sys == SYS_GLO && prn == 255 {
            return 0;
        }
        return -1;
    }
    if !trk && sys == SYS_QZS && inp.len == 52 {
        sys = SYS_SBS;
        prn -= 10;
    }
    match sys {
        x if x == SYS_GPS || x == SYS_QZS => decode_sfrbx_nav(inp, sat, off),
        x if x == SYS_SBS => decode_sfrbx_snav(inp, if trk { sat } else { prn }, off),
        x if x == SYS_GAL => decode_sfrbx_enav(inp, sat, off),
        x if x == SYS_CMP => decode_sfrbx_cnav(inp, sat, off),
        x if x == SYS_GLO => decode_sfrbx_gnav(inp, sat, off, u1(&inp.buff[base + frq_pos..])),
        _ => 0,
    }
}

/// fidelity: decode_rxmqzssl6 — err-free frames only (stat==1), routed by the
/// L6 header service rather than the L6D/L6E message bit
pub fn decode_rxmqzssl6(inp: &mut Raw) -> i32 {
    if inp.len < 272 {
        return -1;
    }
    let p = 6usize;
    let msg = (u16::from_le_bytes([inp.buff[p + 10], inp.buff[p + 11]]) >> 10) & 1;
    let time = u32::from_le_bytes([
        inp.buff[p + 4],
        inp.buff[p + 5],
        inp.buff[p + 6],
        inp.buff[p + 7],
    ]) as f64
        * 1e-3;
    let stat = (u16::from_le_bytes([inp.buff[p + 10], inp.buff[p + 11]]) >> 12) & 3;
    let mut ret = 0;
    if stat == 1 {
        inp.l6frame.copy_from_slice(&inp.buff[p + 14..p + 14 + 250]);
        inp.l6tag = time;
        inp.mcssr.ftag = time;
        let frame = inp.l6frame;
        let mut mc = std::mem::take(&mut inp.mcssr);
        let mut ssr_store = std::mem::take(&mut inp.ssr);
        let mut l6e =
            |fr: &[u8]| -> i32 { crate::mcssr::decode_qzss_l6emsg(&mut mc, fr, &mut ssr_store) };
        ret = crate::l6route::decode_qzss_l6frame(&frame, msg == 0, inp.l6tag, Some(&mut l6e));
        inp.mcssr = mc;
        inp.ssr = ssr_store;
    }
    ret
}

/// fidelity: decode_ubx — checksum gate and message dispatch
fn decode_ubx(inp: &mut Raw) -> i32 {
    let type_ = ((inp.buff[2] as u16) << 8) + inp.buff[3] as u16;
    if !checksum(&inp.buff, inp.len) {
        return -1;
    }
    match type_ {
        ID_RXMRAW => decode_rxmraw(inp),
        ID_RXMRAWX => decode_rxmrawx(inp),
        ID_RXMSFRB => decode_rxmsfrb(inp),
        ID_RXMSFRBX => decode_sfrbx(inp, false),
        ID_NAVSOL => decode_navsol(inp),
        ID_NAVTIME => decode_navtime(inp),
        ID_TRKMEAS => decode_trkmeas(inp),
        ID_TRKD5 => decode_trkd5(inp),
        ID_TRKSFRBX => decode_sfrbx(inp, true),
        ID_RXMQZSSL6 => decode_rxmqzssl6(inp),
        _ => 0,
    }
}

/// fidelity: input_ubxf — frame-oriented file input. Unlike the byte-level
/// input machine, the upstream file wrapper scans at most through i=4096
/// non-sync bytes and returns 0, then reads the rest of the frame in blocks.
pub fn input_ubxf<R: std::io::Read>(inp: &mut Raw, reader: &mut R) -> i32 {
    if inp.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            if sync_ubx(&mut inp.buff, data[0]) {
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    if reader.read_exact(&mut inp.buff[2..6]).is_err() {
        return -2;
    }
    inp.nbyte = 6;
    inp.len = u16::from_le_bytes([inp.buff[4], inp.buff[5]]) as usize + 8;
    if inp.len > MAXRAWLEN {
        inp.nbyte = 0;
        return -1;
    }
    if reader.read_exact(&mut inp.buff[6..inp.len]).is_err() {
        return -2;
    }
    inp.nbyte = 0;
    decode_ubx(inp)
}

/// fidelity: input_ubx operating directly on the shared raw_t lane. This is
/// the STRFMT_UBX branch of upstream input_raw.
pub fn input_ubx_raw(inp: &mut Raw, data: u8) -> i32 {
    if inp.nbyte == 0 {
        if !sync_ubx(&mut inp.buff, data) {
            return 0;
        }
        inp.nbyte = 2;
        return 0;
    }
    inp.buff[inp.nbyte] = data;
    inp.nbyte += 1;
    if inp.nbyte == 6 {
        inp.len = u16::from_le_bytes([inp.buff[4], inp.buff[5]]) as usize + 8;
        if inp.len > MAXRAWLEN {
            inp.nbyte = 0;
            return -1;
        }
    }
    if inp.nbyte < 6 || inp.nbyte < inp.len {
        return 0;
    }
    inp.nbyte = 0;
    decode_ubx(inp)
}

/// compatibility wrapper for callers that keep UBX-specific options beside
/// the shared raw lane. Upstream raw->opt is stream configuration; mirror it
/// before each decode just as the former UBX-only input object did.
pub fn input_ubx(inp: &mut UbxInput, data: u8) -> i32 {
    if inp.raw.opt != inp.opt {
        inp.raw.opt.clone_from(&inp.opt);
    }
    input_ubx_raw(&mut inp.raw, data)
}

fn atoi_c(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1i32;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let mut v = 0i32;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.wrapping_mul(10).wrapping_add((b[i] - b'0') as i32);
        i += 1;
    }
    v.wrapping_mul(sign)
}

fn stoi_c(s: &str) -> i32 {
    /* fidelity: stoi — sscanf("0x%X") first, then atoi. */
    let b = s.as_bytes();
    if b.len() > 2 && b[0] == b'0' && b[1] == b'x' {
        let mut v = 0u32;
        let mut ndig = 0usize;
        for &c in &b[2..] {
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' => (c - b'a') as u32 + 10,
                b'A'..=b'F' => (c - b'A') as u32 + 10,
                _ => break,
            };
            v = v.wrapping_mul(16).wrapping_add(d);
            ndig += 1;
        }
        if ndig > 0 {
            return v as i32;
        }
    }
    atoi_c(s)
}

fn atof_c(s: &str) -> f64 {
    /* decimal/scientific strtod prefix; hexadecimal-floating grammar is not
    used by the upstream command documentation. */
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = 0usize;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return 0.0;
    }
    let mant_end = i;
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let d0 = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > d0 {
            i = j;
        } else {
            i = mant_end;
        }
    }
    s[start..i].parse::<f64>().unwrap_or(0.0)
}

fn push_fixed32(out: &mut Vec<u8>, arg: Option<&str>) {
    let bytes = arg.unwrap_or("").as_bytes();
    let n = bytes.len().min(32);
    out.extend_from_slice(&bytes[..n]);
    out.extend(std::iter::repeat_n(b' ', 32 - n));
}

const UBX_GEN_TABLE: [(&str, u8, [u8; 32]); 37] = [
    (
        "PRT",
        0x00,
        [
            1, 1, 2, 3, 3, 2, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "USB",
        0x1B,
        [
            2, 2, 2, 2, 2, 2, 9, 9, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "MSG",
        0x01,
        [
            1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "NMEA",
        0x17,
        [
            1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "RATE",
        0x08,
        [
            2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "CFG",
        0x09,
        [
            3, 3, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "TP",
        0x07,
        [
            3, 3, 4, 1, 2, 5, 5, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "NAV2",
        0x1A,
        [
            1, 1, 2, 1, 1, 1, 1, 6, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 1, 1, 2, 3, 3, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "DAT",
        0x06,
        [
            8, 8, 7, 7, 7, 7, 7, 7, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "INF",
        0x02,
        [
            1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "RST",
        0x04,
        [
            2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "RXM",
        0x11,
        [
            1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "ANT",
        0x13,
        [
            2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "FXN",
        0x0E,
        [
            3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "SBAS",
        0x16,
        [
            1, 1, 1, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "LIC",
        0x80,
        [
            2, 2, 2, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "TM",
        0x10,
        [
            3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "TM2",
        0x19,
        [
            1, 1, 2, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "TMODE",
        0x1D,
        [
            3, 6, 6, 6, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "EKF",
        0x12,
        [
            1, 1, 1, 1, 3, 2, 2, 1, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "GNSS",
        0x3E,
        [
            1, 1, 1, 1, 1, 1, 1, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "ITFM",
        0x39,
        [
            3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "LOGFILTER",
        0x47,
        [
            1, 1, 2, 2, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "NAV5",
        0x24,
        [
            2, 1, 1, 6, 3, 4, 1, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "NAVX5",
        0x23,
        [
            2, 2, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "ODO",
        0x1E,
        [
            1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "PM2",
        0x3B,
        [
            1, 1, 1, 1, 3, 3, 3, 3, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "PWR",
        0x57,
        [
            1, 1, 1, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "RINV",
        0x34,
        [
            1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "SMGR",
        0x62,
        [
            1, 1, 2, 2, 1, 1, 2, 2, 2, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "TMODE2",
        0x3D,
        [
            1, 1, 2, 6, 6, 6, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "TMODE3",
        0x71,
        [
            1, 1, 2, 6, 6, 6, 4, 4, 4, 1, 3, 3, 3, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "TPS",
        0x31,
        [
            1, 1, 1, 1, 5, 5, 3, 3, 3, 3, 6, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "TXSLOT",
        0x53,
        [
            1, 1, 1, 1, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "VALDEL",
        0x8C,
        [
            1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "VALGET",
        0x8B,
        [
            1, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
    (
        "VALSET",
        0x8A,
        [
            1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ],
    ),
];

/// fidelity: gen_ubx — generate a UBX CFG binary message from the upstream
/// command string table, including zero-filled missing parameters and the
/// upstream default-U1 treatment of variable extra arguments.
pub fn gen_ubx(msg: &str, buff: &mut [u8]) -> usize {
    const FU1: u8 = 1;
    const FU2: u8 = 2;
    const FU4: u8 = 3;
    const FI1: u8 = 4;
    const FI2: u8 = 5;
    const FI4: u8 = 6;
    const FR4: u8 = 7;
    const FR8: u8 = 8;
    const FS32: u8 = 9;
    let args: Vec<&str> = msg.split(' ').filter(|s| !s.is_empty()).take(32).collect();
    if args.is_empty() || !args[0].starts_with("CFG-") {
        return 0;
    }
    let Some(&(_, id, prm)) = UBX_GEN_TABLE
        .iter()
        .find(|(cmd, _, _)| args[0][4..] == **cmd)
    else {
        return 0;
    };
    let narg = args.len();
    let mut out = vec![0xB5, 0x62, 0x06, id, 0, 0];
    let mut j = 1usize;
    while prm[j - 1] != 0 || j < narg {
        let arg = if j < narg { Some(args[j]) } else { None };
        let v = arg.map(stoi_c).unwrap_or(0);
        match prm[j - 1] {
            FU1 => out.push(v as u8),
            FU2 => out.extend_from_slice(&(v as u16).to_le_bytes()),
            FU4 => out.extend_from_slice(&(v as u32).to_le_bytes()),
            FI1 => out.push(v as i8 as u8),
            FI2 => out.extend_from_slice(&(v as i16).to_le_bytes()),
            FI4 => out.extend_from_slice(&v.to_le_bytes()),
            FR4 => out.extend_from_slice(&(arg.map(atof_c).unwrap_or(0.0) as f32).to_le_bytes()),
            FR8 => out.extend_from_slice(&arg.map(atof_c).unwrap_or(0.0).to_le_bytes()),
            FS32 => push_fixed32(&mut out, arg),
            _ => out.push(v as u8),
        }
        j += 1;
    }
    let n = out.len() + 2;
    let payload_len = (n - 8) as u16;
    out[4..6].copy_from_slice(&payload_len.to_le_bytes());
    let mut cka = 0u8;
    let mut ckb = 0u8;
    for &b in &out[2..] {
        cka = cka.wrapping_add(b);
        ckb = ckb.wrapping_add(cka);
    }
    out.push(cka);
    out.push(ckb);
    let copy = out.len().min(buff.len());
    buff[..copy].copy_from_slice(&out[..copy]);
    if copy < out.len() {
        0
    } else {
        n
    }
}
