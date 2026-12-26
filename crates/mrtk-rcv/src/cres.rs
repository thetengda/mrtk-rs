//! fidelity: mrtk_rcv_crescent.c — $BIN frame sync/checksum plus bin1/65/66/
//! 76/80/94/95/96 decode lanes. bin76 carries dual-frequency GPS raw with
//! per-band signal-plan slot assignment; bin65/66 carry GLONASS ephemeris/raw.

use crate::sbf::Raw;
use mrtk_core::time::Gtime;
use mrtk_rtcm::msm::{
    code2freq_idx_plan, code2freq_plan, sigplan_default, SigPlan, CLIGHT, SNR_UNIT, SYS_GLO,
};

pub const FREQ1: f64 = 1.57542E9;
pub const FREQ2: f64 = 1.22760E9;
const SNR2CN0_L1: f64 = 30.0;
const SNR2CN0_L2: f64 = 30.0;
const MAXPRNGPS: u32 = 32;
const CODE_L1C: u8 = 1;
const CODE_L2P: u8 = 19;
const CODE_NONE: u8 = 0;
const NFREQ: usize = 5;
const MAXOBS: usize = 64;
const MAXRAWLEN: usize = 16384;

fn u2(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn u4(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn i2(b: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([b[off], b[off + 1]])
}
#[allow(dead_code)]
fn i4(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn r8(b: &[u8], off: usize) -> f64 {
    f64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

fn sync_cres(buff: &mut [u8; 4], data: u8) -> bool {
    buff[0] = buff[1];
    buff[1] = buff[2];
    buff[2] = buff[3];
    buff[3] = data;
    &buff[..] == b"$BIN"
}

/// fidelity: chksum — byte-sum over bytes 8..len-4, then CRLF
fn chksum(buff: &[u8], len: usize) -> bool {
    let mut sum = 0u16;
    for i in 8..len - 4 {
        sum = sum.wrapping_add(buff[i] as u16);
    }
    (sum >> 8) as u8 == buff[len - 3]
        && (sum & 0xFF) as u8 == buff[len - 4]
        && buff[len - 2] == 0x0D
        && buff[len - 1] == 0x0A
}

/// fidelity: decode_cresraw2 — bin 76 dual-frequency raw
fn decode_cresraw2(raw: &mut Raw) -> i32 {
    if raw.len != 460 {
        return -1;
    }
    let buff = raw.buff[..raw.len].to_vec();
    let p_off = 8usize;
    let tow = r8(&buff, p_off);
    let week = u2(&buff, p_off + 8) as i32;
    let tows = (tow * 1000.0 + 0.5).floor() / 1000.0; /* round by 1ms */
    let time = Gtime::gpst(week, tows);
    /* time tag offset correction */
    let mut toff = 0.0;
    if raw.opt.contains("-TTCORR") {
        toff = CLIGHT * (tows - tow);
    }
    let mut n = 0usize;
    if time.timediff(&raw.time).abs() < 1e-9 {
        n = raw.obs.n;
    }
    let freq = [FREQ1, FREQ2];
    let codes = [CODE_L1C, CODE_L2P];
    let mut obs = std::mem::take(&mut raw.obs);
    let pbase = p_off + 16;
    for i in 0..15usize {
        if n >= MAXOBS {
            break;
        }
        let word1 = u4(&buff, pbase + 324 + 4 * i); /* L1CACodeMSBsPRN */
        let prn = word1 & 0xFF;
        if prn == 0 {
            continue;
        }
        let sat = mrtk_rtcm::msm::satno_of(if prn <= MAXPRNGPS { 1 } else { 2 }, prn as i32);
        if sat == 0 {
            continue;
        }
        let pr1 = ((word1 >> 13) as f64) * 256.0; /* upper 19bit of L1CA pseudorange */
        let mut pr = [0.0f64; 2];
        let mut cp = [0.0f64; 2];
        let mut dop = [0.0f64; 2];
        let mut snr = [0.0f64; 2];
        let mut lli = [0i32; 2];
        let w1 = u4(&buff, pbase + 144 + 12 * i); /* L1CASatObs */
        let w2 = u4(&buff, pbase + 148 + 12 * i);
        let w3 = u4(&buff, pbase + 152 + 12 * i);
        let sn = w1 & 0xFFF;
        snr[0] = if sn == 0 {
            0.0
        } else {
            10.0 * (0.1024 * sn as f64).log10() + SNR2CN0_L1
        };
        let sc = w1 >> 24;
        if raw.time.sec != 0 {
            lli[0] = (sc as i32 - (raw.lockt[(sat - 1) as usize][0] as u8) as i32 > 0) as i32;
        }
        lli[0] |= if (w1 >> 12) & 7 != 0 { 2 } else { 0 };
        raw.lockt[(sat - 1) as usize][0] = sc as u8 as f64;
        dop[0] = ((w2 >> 1) & 0x7FFFFF) as f64 / 512.0;
        if (w2 >> 24) & 1 != 0 {
            dop[0] = -dop[0];
        }
        pr[0] = pr1 + (w3 & 0xFFFF) as f64 / 256.0;
        cp[0] = (pr[0] * freq[0] / CLIGHT / 8192.0).floor() * 8192.0;
        cp[0] += (w2 & 0xFE000000).wrapping_add((w3 & 0xFFFF0000) >> 7) as f64 / 524288.0;
        if cp[0] - pr[0] * freq[0] / CLIGHT < -4096.0 {
            cp[0] += 8192.0;
        } else if cp[0] - pr[0] * freq[0] / CLIGHT > 4096.0 {
            cp[0] -= 8192.0;
        }
        if i < 12 {
            let w1 = u4(&buff, pbase + 12 * i); /* L2PSatObs */
            let w2 = u4(&buff, pbase + 4 + 12 * i);
            let w3 = u4(&buff, pbase + 8 + 12 * i);
            let sn = w1 & 0xFFF;
            snr[1] = if sn == 0 {
                0.0
            } else {
                10.0 * (0.1164 * sn as f64).log10() + SNR2CN0_L2
            };
            let sc = w1 >> 24;
            if raw.time.sec == 0 {
                lli[1] = (sc as i32 - (raw.lockt[(sat - 1) as usize][1] as u8) as i32 > 0) as i32;
            }
            lli[1] |= if (w1 >> 12) & 7 != 0 { 2 } else { 0 };
            raw.lockt[(sat - 1) as usize][1] = sc as u8 as f64;
            dop[1] = ((w2 >> 1) & 0x7FFFFF) as f64 / 512.0;
            if (w2 >> 24) & 1 != 0 {
                dop[1] = -dop[1];
            }
            pr[1] = (w3 & 0xFFFF) as f64 / 256.0;
            if pr[1] != 0.0 {
                pr[1] += pr1;
                if pr[1] - pr[0] < -128.0 {
                    pr[1] += 256.0;
                } else if pr[1] - pr[0] > 128.0 {
                    pr[1] -= 256.0;
                }
                cp[1] = (pr[1] * freq[1] / CLIGHT / 8192.0).floor() * 8192.0;
                cp[1] += (w2 & 0xFE000000).wrapping_add((w3 & 0xFFFF0000) >> 7) as f64 / 524288.0;
                if cp[1] - pr[1] * freq[1] / CLIGHT < -4096.0 {
                    cp[1] += 8192.0;
                } else if cp[1] - pr[1] * freq[1] / CLIGHT > 4096.0 {
                    cp[1] -= 8192.0;
                }
            } else {
                cp[1] = 0.0;
            }
        }
        let d = &mut obs.data[n];
        d.time = time;
        d.sat = sat;
        for j in 0..NFREQ {
            d.l[j] = 0.0;
            d.p[j] = 0.0;
            d.d[j] = 0.0;
            d.snr[j] = 0;
            d.lli[j] = 0;
            d.code[j] = CODE_NONE;
        }
        /* each band at its slot in the signal plan, dropped without one (P-20, #649) */
        let sys = crate::sbf::sys_of_sat_pub(sat);
        let nj = if i < 12 { 2 } else { 1 };
        for j in 0..nj {
            let f = code2freq_idx_plan(sys, codes[j], &raw.sigplan);
            if f < 0 || f as usize >= NFREQ {
                continue;
            }
            let f = f as usize;
            d.p[f] = if pr[j] == 0.0 { 0.0 } else { pr[j] - toff };
            d.l[f] = if cp[j] == 0.0 {
                0.0
            } else {
                cp[j] - toff * freq[j] / CLIGHT
            };
            d.d[f] = (-(dop[j] as f32)) as f64;
            d.snr[f] = (snr[j] / SNR_UNIT + 0.5) as u16;
            d.lli[f] = lli[j] as u8;
            d.code[f] = codes[j];
        }
        n += 1;
    }
    obs.n = n;
    raw.obs = obs;
    raw.time = time;
    if raw.opt.contains("-ENAGLO") {
        return 0; /* glonass follows */
    }
    1
}

/// fidelity: decode_cresraw — bin 96 single-frequency raw phase and code
fn decode_cresraw(raw: &mut Raw) -> i32 {
    if raw.len != 312 {
        return -1;
    }
    const CLIGHT: f64 = 299792458.0;
    const FREQ1: f64 = 1.57542e9;
    const SNR_UNIT: f64 = 0.001;
    const SNR2CN0_L1: f64 = 30.0;
    let b = raw.buff;
    let week = u16::from_le_bytes([b[8 + 2], b[8 + 3]]) as i32;
    let tow = f64::from_le_bytes(b[8 + 4..8 + 12].try_into().unwrap());
    let tows = (tow * 1000.0 + 0.5).floor() / 1000.0;
    let time = mrtk_core::time::Gtime::gpst(week, tows);
    let mut toff = 0.0;
    if raw.opt.contains("-TTCORR") {
        toff = CLIGHT * (tows - tow);
    }
    let mut n = 0usize;
    for i in 0..12 {
        let p = 8 + 12 + i * 24;
        if p + 24 > b.len() {
            break;
        }
        let word1 = u32::from_le_bytes(b[p..p + 4].try_into().unwrap());
        let word2 = i32::from_le_bytes(b[p + 4..p + 8].try_into().unwrap());
        let prn = (word1 & 0xFF) as i32;
        if prn == 0 {
            continue;
        }
        /* GPS 1-32, SBAS beyond — canonical SBS band 183+ */
        let sat = if prn <= 32 {
            prn
        } else if (120..=158).contains(&prn) {
            prn - 120 + 183
        } else {
            continue;
        };
        let pr = f64::from_le_bytes(b[p + 8..p + 16].try_into().unwrap()) - toff;
        let mut cp = f64::from_le_bytes(b[p + 16..p + 24].try_into().unwrap()) - toff;
        if word2 & 1 == 0 {
            cp = 0.0;
        }
        let sn = ((word1 >> 8) & 0xFF) as f64;
        let snr = if sn == 0.0 {
            0.0
        } else {
            10.0 * (0.8192 * sn).log10() + SNR2CN0_L1
        };
        let sc = (word1 >> 24) as u8;
        let mut lli = 0u8;
        if raw.time.sec != 0 {
            lli = (sc as i32 - (raw.lockt[(sat - 1) as usize][0] as u8) as i32 > 0) as u8;
        }
        raw.lockt[(sat - 1) as usize][0] = sc as f64;
        let dop = (word2 / 16) as f64 / 4096.0;
        if n < raw.obs.data.len() {
            let e = &mut raw.obs.data[n];
            e.time = time;
            e.sat = sat;
            e.p[0] = pr;
            e.l[0] = cp * FREQ1 / CLIGHT;
            e.d[0] = (-(dop * FREQ1 / CLIGHT)) as f32 as f64;
            e.snr[0] = (snr / SNR_UNIT + 0.5) as u16;
            e.lli[0] = lli;
            e.code[0] = 1;
            n += 1;
        }
    }
    raw.time = time;
    raw.obs.n = n;
    1
}

/// fidelity: decode_creseph — bin 95 GPS LNAV subframes repacked from ten
/// 32-bit receiver words per subframe; unchanged suppression uses IODE only.
fn decode_creseph(raw: &mut Raw) -> i32 {
    if raw.len != 140 {
        return -1;
    }
    let b = raw.buff;
    let prn = u2(&b, 8) as i32;
    if !(1..=32).contains(&prn) {
        return -1;
    }
    let sat = prn;
    let mut frame = [0u8; 90];
    for i in 0..3 {
        for j in 0..10 {
            let word = u4(&b, 8 + 8 + i * 40 + j * 4) >> 6;
            for k in 0..3 {
                frame[i * 30 + j * 3 + k] = (word >> (8 * (2 - k))) as u8;
            }
        }
    }
    let Some(mut eph) = mrtk_nav::lnav::decode_frame_eph(&frame, |week| {
        mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
    }) else {
        return -1;
    };
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_eph[(sat - 1) as usize].iode {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: sat2freq for the GLONASS raw lane — ephemeris frequency channel
/// first, then raw->nav.glo_fcn; no channel means the upstream zero-frequency
/// sentinel path rather than inventing a default.
fn sat2freq_cres(raw: &Raw, sat: i32, code: u8) -> f64 {
    let prn = sat - 32;
    let fcn = if let Some(geph) = raw.nav_geph.iter().find(|g| g.sat == sat) {
        geph.frq
    } else if (1..=27).contains(&prn) && raw.glo_fcn[(prn - 1) as usize] > 0 {
        raw.glo_fcn[(prn - 1) as usize] as i32 - 8
    } else {
        return 0.0;
    };
    code2freq_plan(SYS_GLO, code, fcn, &raw.sigplan)
}

/// fidelity: decode_cresgloraw — bin 66 GLONASS raw phase and code. The L2
/// LLI `!raw->time.sec` condition is an upstream inversion and is mirrored.
fn decode_cresgloraw(raw: &mut Raw) -> i32 {
    if !raw.opt.contains("-ENAGLO") {
        return 0;
    }
    if raw.len != 364 {
        return -1;
    }
    let buff = raw.buff[..raw.len].to_vec();
    let tow = r8(&buff, 8);
    let week = u2(&buff, 16) as i32;
    let tows = (tow * 1000.0 + 0.5).floor() / 1000.0;
    let time = Gtime::gpst(week, tows);
    let mut toff = 0.0;
    if raw.opt.contains("-TTCORR") {
        toff = CLIGHT * (tows - tow);
    }
    let mut n = 0usize;
    if time.timediff(&raw.time).abs() < 1e-9 {
        n = raw.obs.n;
    }
    let mut obs = std::mem::take(&mut raw.obs);
    for i in 0..12usize {
        if n >= MAXOBS {
            break;
        }
        let word1 = u4(&buff, 24 + 288 + 4 * i);
        let prn = (word1 & 0xFF) as i32;
        if prn == 0 {
            continue;
        }
        let sat = mrtk_rtcm::msm::satno_of(SYS_GLO, prn);
        if sat == 0 {
            continue;
        }
        let pr1 = ((word1 >> 13) as f64) * 256.0;
        let mut freq = [0.0; 2];
        let mut pr = [0.0; 2];
        let mut cp = [0.0; 2];
        let mut dop = [0.0; 2];
        let mut snr = [0.0; 2];
        let mut lli = [0i32; 2];
        freq[0] = sat2freq_cres(raw, sat, 1);
        freq[1] = sat2freq_cres(raw, sat, CODE_L2P);
        for j in 0..2usize {
            let base = 24 + 144 * j + 12 * i;
            let w1 = u4(&buff, base);
            let w2 = u4(&buff, base + 4);
            let w3 = u4(&buff, base + 8);
            let sn = w1 & 0xFFF;
            snr[j] = if sn == 0 {
                0.0
            } else {
                let scale = if j == 0 { 0.1024 } else { 0.1164 };
                10.0 * (scale * sn as f64).log10() + 30.0
            };
            let sc = w1 >> 24;
            if j == 0 && raw.time.sec != 0 {
                lli[j] = (sc as i32 - (raw.lockt[(sat - 1) as usize][j] as u8) as i32 > 0) as i32;
            }
            if j == 1 && raw.time.sec == 0 {
                lli[j] = (sc as i32 - (raw.lockt[(sat - 1) as usize][j] as u8) as i32 > 0) as i32;
            }
            lli[j] |= if (w1 >> 12) & 7 != 0 { 2 } else { 0 };
            raw.lockt[(sat - 1) as usize][j] = sc as f64;
            dop[j] = ((w2 >> 1) & 0x7FFFFF) as f64 / 512.0;
            if (w2 >> 24) & 1 != 0 {
                dop[j] = -dop[j];
            }
            pr[j] = (w3 & 0xFFFF) as f64 / 256.0;
            if j == 0 {
                pr[j] += pr1;
            } else if pr[j] != 0.0 {
                pr[j] += pr1;
                if pr[j] - pr[0] < -128.0 {
                    pr[j] += 256.0;
                } else if pr[j] - pr[0] > 128.0 {
                    pr[j] -= 256.0;
                }
            } else {
                cp[j] = 0.0;
                continue;
            }
            cp[j] = (pr[j] * freq[j] / CLIGHT / 8192.0).floor() * 8192.0;
            cp[j] += (w2 & 0xFE000000).wrapping_add((w3 & 0xFFFF0000) >> 7) as f64 / 524288.0;
            if cp[j] - pr[j] * freq[j] / CLIGHT < -4096.0 {
                cp[j] += 8192.0;
            } else if cp[j] - pr[j] * freq[j] / CLIGHT > 4096.0 {
                cp[j] -= 8192.0;
            }
        }
        let d = &mut obs.data[n];
        d.time = time;
        d.sat = sat;
        for j in 0..NFREQ {
            d.l[j] = 0.0;
            d.p[j] = 0.0;
            d.d[j] = 0.0;
            d.snr[j] = 0;
            d.lli[j] = 0;
            d.code[j] = CODE_NONE;
        }
        for j in 0..2usize {
            let code = if j == 0 { 1 } else { CODE_L2P };
            let f = code2freq_idx_plan(SYS_GLO, code, &raw.sigplan);
            if f < 0 || f as usize >= NFREQ {
                continue;
            }
            let f = f as usize;
            d.p[f] = if pr[j] == 0.0 { 0.0 } else { pr[j] - toff };
            d.l[f] = if cp[j] == 0.0 {
                0.0
            } else {
                cp[j] - toff * freq[j] / CLIGHT
            };
            d.d[f] = (-(dop[j] as f32)) as f64;
            d.snr[f] = (snr[j] / SNR_UNIT + 0.5) as u16;
            d.lli[f] = lli[j] as u8;
            d.code[f] = code;
        }
        n += 1;
    }
    obs.n = n;
    raw.obs = obs;
    raw.time = time;
    1
}

/// fidelity: decode_cresgloeph — bin 65 five GLONASS strings, receiver
/// 4-byte group byte reversal and IODE-only unchanged suppression.
fn decode_cresgloeph(raw: &mut Raw) -> i32 {
    if !raw.opt.contains("-ENAGLO") {
        return 0;
    }
    let b = raw.buff;
    let prn = b[8] as i32;
    let frq = b[9] as i32 - 8;
    if !(1..=24).contains(&prn) {
        return -1;
    }
    let sat = 32 + prn;
    let idx = (sat - 1) as usize;
    let mut pos = 16usize;
    for _i in 0..5usize {
        let mut string = [0u8; 12];
        for j in 0..3usize {
            for k in 0..4usize {
                string[j * 4 + (3 - k)] = b[pos];
                pos += 1;
            }
        }
        let no = crate::mcssr::getbitu(&string, 1, 4) as usize;
        if !(1..=5).contains(&no) {
            return -1;
        }
        raw.subfrm[idx][(no - 1) * 10..no * 10].copy_from_slice(&string[..10]);
    }
    let subframe = raw.subfrm[idx];
    let Some(mut geph) = mrtk_nav::glostr::decode_glostr_eph(&subframe, raw.time) else {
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
    raw.ephset = 0;
    2
}

/// fidelity: decode_crespos — bin 1 receiver position/velocity is trace-only
/// upstream; it mutates no raw state and produces no event.
fn decode_crespos(raw: &Raw) -> i32 {
    if raw.len != 64 {
        -1
    } else {
        0
    }
}

/// fidelity: decode_cresionutc — bin 94 decoded GPS ionosphere/UTC scalars.
fn decode_cresionutc(raw: &mut Raw) -> i32 {
    if raw.len != 108 {
        return -1;
    }
    let b = raw.buff;
    for i in 0..8 {
        raw.ion_gps[i] = r8(&b, 8 + i * 8);
    }
    raw.utc_gps[0] = r8(&b, 8 + 64);
    raw.utc_gps[1] = r8(&b, 8 + 72);
    raw.utc_gps[2] = u4(&b, 8 + 80) as f64;
    raw.utc_gps[3] = u2(&b, 8 + 84) as f64;
    raw.utc_gps[4] = i2(&b, 8 + 90) as f64;
    9
}

/// fidelity: decode_creswaas — bin 80 WAAS/SBAS message with receiver-time
/// week rollover and eight big-endian 32-bit words truncated to 29 bytes.
fn decode_creswaas(raw: &mut Raw) -> i32 {
    if raw.len != 52 {
        return -1;
    }
    let b = raw.buff;
    let prn = u2(&b, 8) as i32;
    if !(120..=158).contains(&prn) {
        return -1;
    }
    raw.sbs_prn = prn;
    raw.sbs_tow = u4(&b, 8 + 4) as i32;
    let (mut week, tow) = raw.time.time2gpst();
    if (raw.sbs_tow as f64) < tow - 302400.0 {
        week += 1;
    } else if raw.sbs_tow as f64 > tow + 302400.0 {
        week -= 1;
    }
    raw.sbs_week = week;
    let mut k = 0usize;
    for i in 0..8 {
        let word = u4(&b, 8 + 8 + i * 4);
        for j in 0..4 {
            if k < 29 {
                raw.sbs_msg[k] = (word >> ((3 - j) * 8)) as u8;
                k += 1;
            }
        }
    }
    raw.sbs_msg[28] &= 0xC0;
    3
}

/// fidelity: decode_cres — checksum + type dispatch
fn decode_cres(raw: &mut Raw) -> i32 {
    let len = raw.len;
    if !chksum(&raw.buff[..len], len) {
        return -1;
    }
    let type_ = u2(&raw.buff, 4);
    match type_ {
        1 => decode_crespos(raw),
        65 => decode_cresgloeph(raw),
        66 => decode_cresgloraw(raw),
        76 => decode_cresraw2(raw),
        80 => decode_creswaas(raw),
        94 => decode_cresionutc(raw),
        95 => decode_creseph(raw),
        96 => decode_cresraw(raw),
        _ => 0,
    }
}

/// fidelity: input_cresf — frame-oriented file input with upstream's
/// 4096-byte sync scan limit and block reads. EOF or a short frame read
/// returns -2.
pub fn input_cresf<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    if raw.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            let mut win = raw.cres_win;
            let hit = sync_cres(&mut win, data[0]);
            raw.cres_win = win;
            if hit {
                raw.buff[..4].copy_from_slice(b"$BIN");
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    if reader.read_exact(&mut raw.buff[4..8]).is_err() {
        return -2;
    }
    raw.nbyte = 8;
    raw.len = u2(&raw.buff, 6) as usize + 12;
    if raw.len > MAXRAWLEN {
        raw.nbyte = 0;
        return -1;
    }
    if reader.read_exact(&mut raw.buff[8..raw.len]).is_err() {
        return -2;
    }
    raw.nbyte = 0;
    decode_cres(raw)
}

/// fidelity: input_cres — $BIN sync byte machine
pub fn input_cres(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        let mut win = [
            raw.cres_win[0],
            raw.cres_win[1],
            raw.cres_win[2],
            raw.cres_win[3],
        ];
        if !sync_cres(&mut win, data) {
            raw.cres_win = win;
            return 0;
        }
        raw.cres_win = win;
        raw.buff[0] = b'$';
        raw.buff[1] = b'B';
        raw.buff[2] = b'I';
        raw.buff[3] = b'N';
        raw.nbyte = 4;
        return 0;
    }
    raw.buff[raw.nbyte] = data;
    raw.nbyte += 1;
    if raw.nbyte == 8 {
        raw.len = (u2(&raw.buff, 6) as usize) + 12;
        if raw.len > raw.buff.len() {
            raw.nbyte = 0;
            return -1;
        }
    }
    if raw.nbyte < 8 || raw.nbyte < raw.len {
        return 0;
    }
    raw.nbyte = 0;
    decode_cres(raw)
}

/// default plan helper for tests
pub fn default_plan() -> SigPlan {
    sigplan_default()
}
