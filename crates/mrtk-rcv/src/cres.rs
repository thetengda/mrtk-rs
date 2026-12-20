//! fidelity: mrtk_rcv_crescent.c bin 76 lane — $BIN frame sync, checksum,
//! decode_cresraw2 dual-frequency raw (L1C/A + L2P) with per-band signal-plan
//! slot assignment. Other crescent message types land with the receiver lane

use crate::sbf::Raw;
use mrtk_core::time::Gtime;
use mrtk_rtcm::msm::{code2freq_idx_plan, sigplan_default, SigPlan, CLIGHT, SNR_UNIT};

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

fn u2(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn u4(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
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
            lli[0] =
                ((sc as u8).wrapping_sub(raw.lockt[(sat - 1) as usize][0] as u8) as i32 > 0) as i32;
        }
        lli[0] |= if (w1 >> 12) & 7 != 0 { 2 } else { 0 };
        raw.lockt[(sat - 1) as usize][0] = sc as u8 as u16;
        dop[0] = ((w2 >> 1) & 0x7FFFFF) as f64 / 512.0;
        if (w2 >> 24) & 1 != 0 {
            dop[0] = -dop[0];
        }
        pr[0] = pr1 + (w3 & 0xFFFF) as f64 / 256.0;
        cp[0] = (pr[0] * freq[0] / CLIGHT / 8192.0).floor() * 8192.0;
        cp[0] += (((w2 & 0xFE000000) as u64) + (((w3 & 0xFFFF0000) >> 7) as u64)) as f64 / 524288.0;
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
                lli[1] = ((sc as u8).wrapping_sub(raw.lockt[(sat - 1) as usize][1] as u8) as i32
                    > 0) as i32;
            }
            lli[1] |= if (w1 >> 12) & 7 != 0 { 2 } else { 0 };
            raw.lockt[(sat - 1) as usize][1] = sc as u8 as u16;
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
                cp[1] += (((w2 & 0xFE000000) as u64) + (((w3 & 0xFFFF0000) >> 7) as u64)) as f64
                    / 524288.0;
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
            d.d[f] = -dop[j];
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

/// fidelity: decode_cres — checksum + type dispatch (bin 76 lane only)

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
            lli = ((sc.wrapping_sub(raw.lockt[(sat - 1) as usize][0] as u8)) as i8 > 0) as u8;
        }
        raw.lockt[(sat - 1) as usize][0] = sc as u16;
        let dop = word2 as f64 / 16.0 / 4096.0;
        if n < raw.obs.data.len() {
            let e = &mut raw.obs.data[n];
            e.time = time;
            e.sat = sat;
            e.p[0] = pr;
            e.l[0] = cp * FREQ1 / CLIGHT;
            e.d[0] = (-(dop * FREQ1 / CLIGHT)) as f32 as f64;
            e.snr[0] = (snr / SNR_UNIT / 1000.0 + 0.5) as u16;
            e.lli[0] = lli;
            e.code[0] = 1;
            n += 1;
        }
    }
    raw.time = time;
    raw.obs.n = n;
    1
}

fn decode_cres(raw: &mut Raw) -> i32 {
    let len = raw.len;
    if !chksum(&raw.buff[..len], len) {
        return -1;
    }
    let type_ = u2(&raw.buff, 4);
    match type_ {
        76 => decode_cresraw2(raw),
        96 => decode_cresraw(raw),
        _ => 0,
    }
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
        if raw.len > 8192 {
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
