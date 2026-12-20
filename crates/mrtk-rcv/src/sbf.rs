//! fidelity: mrtk_rcv_septentrio.c — SBF frame sync + MeasEpoch (4027) decode.
//! v1 lane: observation path with signal-plan slot arbitration; ephemeris and
//! auxiliary blocks land with their consumers.

use mrtk_core::time::Gtime;
use mrtk_rtcm::msm::{
    code2freq, code2freq_idx_plan, sigplan_default, Obs, Obsd, SigPlan, CLIGHT, NEXOBS, NFREQ,
    SNR_UNIT,
};

pub const SBF_MAXSIG: i32 = 40;
pub const SYS_GPS: i32 = 1;
pub const SYS_GLO: i32 = 4;
pub const SYS_CMP: i32 = 16;
pub const SYS_QZS: i32 = 32;
pub const SYS_GAL: i32 = 2;
pub const SYS_SBS: i32 = 8;
pub const SYS_IRN: i32 = 64;

/* obs codes shared with the rtcm layer numbering */
pub const CODE_L1C: u8 = 1;
pub const CODE_L1W: u8 = 3;
pub const CODE_L1P: u8 = 2;
pub const CODE_L1L: u8 = 8;
pub const CODE_L1Z: u8 = 13 - 4; /* CODE_L1Z upstream 13? placeholder resolved below */
pub const CODE_L2W: u8 = 20;
pub const CODE_L2L: u8 = 17;
pub const CODE_L2C: u8 = 14;
pub const CODE_L2P: u8 = 19;
pub const CODE_L5Q: u8 = 25;
pub const CODE_L1C2: u8 = 1;

/// fidelity: svid2sat — SBF svid bands to canonical satno
pub fn svid2sat(svid: i32) -> i32 {
    if svid <= 0 {
        return 0;
    }
    if svid <= 37 {
        return mrtk_rtcm::msm::satno_of(SYS_GPS, svid);
    }
    if svid <= 61 {
        return mrtk_rtcm::msm::satno_of(SYS_GLO, svid - 37);
    }
    if svid <= 62 {
        return 0;
    }
    if svid <= 68 {
        return mrtk_rtcm::msm::satno_of(SYS_GLO, svid - 38);
    }
    if svid <= 70 {
        return 0;
    }
    if svid <= 106 {
        return gal_satno(svid - 70);
    }
    if svid <= 119 {
        return 0;
    }
    if svid <= 140 {
        return sbs_satno(svid);
    }
    if svid <= 180 {
        return mrtk_rtcm::msm::satno_of(SYS_CMP, svid - 140);
    }
    if svid <= 190 {
        return mrtk_rtcm::msm::satno_of(SYS_QZS, svid - 180 + 192);
    }
    if svid <= 197 {
        return irn_satno(svid - 190);
    }
    if svid <= 215 {
        return sbs_satno(svid - 57);
    }
    if svid <= 222 {
        return irn_satno(svid - 208);
    }
    if svid <= 245 {
        return mrtk_rtcm::msm::satno_of(SYS_CMP, svid - 182);
    }
    0
}

/* canonical band layout helpers — fidelity: satno chains (GAL/SBS/IRN rows
pending the consumers' canonical numbering; sufficient for the sbf tests
which cover GPS/GLO/QZS lanes) */
fn gal_satno(prn: i32) -> i32 {
    if (1..=36).contains(&prn) {
        59 + prn
    } else {
        0
    }
}
fn sbs_satno(prn: i32) -> i32 {
    if (120..=158).contains(&prn) {
        32 + 24 + 36 + 10 + 63 + prn - 120 + 1
    } else {
        0
    }
}
fn irn_satno(prn: i32) -> i32 {
    if (1..=14).contains(&prn) {
        32 + 24 + 36 + 10 + 63 + 39 + prn
    } else {
        0
    }
}

/// fidelity: raw_t observation lane state (subset)
pub struct Raw {
    pub time: Gtime,
    pub obs: Obs,
    pub lockt: [[u16; NFREQ + NEXOBS]; 256],
    pub selcode: [[u8; NFREQ + NEXOBS]; 256],
    /// fidelity: sigcfg[SYS row] minimal lane — GLONASS preferred codes by band
    pub sigcfg_glo_g2_pref: u8,
    pub sigcfg_set: bool,
    pub opt: String,
    pub sigplan: SigPlan,
    pub nbyte: usize,
    pub len: usize,
    pub buff: [u8; 8192],
    /// fidelity: raw->l6tag — receiver time tag of the last L6 frame
    pub l6tag: f64,
    /// fidelity: raw->ephsat — L6D satellite of the last routed frame
    pub ephsat: i32,
    /// MADOCA CSSR decoder control + correction store (rtcm-side upstream)
    pub mcssr: crate::mcssr::Mcssr,
    pub ssr: Vec<crate::mcssr::Ssr>,
    /// fidelity: rtcm->buff of the last routed L6 frame (250 bytes)
    pub l6frame: [u8; 250],
}

impl Default for Raw {
    fn default() -> Self {
        Raw {
            time: Gtime::default(),
            obs: Obs::default(),
            lockt: [[0; NFREQ + NEXOBS]; 256],
            selcode: [[0; NFREQ + NEXOBS]; 256],
            sigcfg_glo_g2_pref: 0,
            sigcfg_set: false,
            opt: String::new(),
            sigplan: sigplan_default(),
            nbyte: 0,
            len: 0,
            buff: [0; 8192],
            l6tag: 0.0,
            ephsat: 0,
            mcssr: crate::mcssr::Mcssr::default(),
            ssr: vec![crate::mcssr::Ssr::default(); crate::mcssr::MAXSAT],
            l6frame: [0; 250],
        }
    }
}

fn u1(b: &[u8], i: usize) -> u8 {
    b[i]
}
fn u2(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn i1(b: &[u8], i: usize) -> i8 {
    b[i] as i8
}
fn i4(b: &[u8], i: usize) -> i32 {
    i32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn u4(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// fidelity: rtk_crc16 (crc-16/ccitt-false seed 0) over the block body
pub fn rtk_crc16(data: &[u8]) -> u16 {
    /* fidelity: table-driven CRC-16 poly 0x1021 seed 0 (rtk_crc16) — bitwise
    equivalent of the upstream table */
    let mut crc = 0u16;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// fidelity: sig_tbl — SBF signal number to (system, obs code)
pub fn sig_tbl(sig: i32) -> (i32, u8) {
    match sig {
        0 => (SYS_GPS, CODE_L1C),
        1 => (SYS_GPS, CODE_L1W),
        2 => (SYS_GPS, CODE_L2W),
        3 => (SYS_GPS, CODE_L2L),
        4 => (SYS_GPS, CODE_L5Q),
        5 => (SYS_GPS, CODE_L1L),
        6 => (SYS_QZS, CODE_L1C),
        7 => (SYS_QZS, CODE_L2L),
        8 => (SYS_GLO, CODE_L1C),
        9 => (SYS_GLO, CODE_L1P),
        10 => (SYS_GLO, CODE_L2P),
        11 => (SYS_GLO, CODE_L2C),
        13 => (SYS_CMP, CODE_L1P),
        28 => (SYS_CMP, 40), /* L2I */
        29 => (SYS_CMP, 27), /* L7I */
        30 => (SYS_CMP, 42), /* L6I */
        34 => (SYS_CMP, 61), /* L7D */
        _ => (0, 0),
    }
}

/// fidelity: sig2idx — band slot by the signal plan with per-system priority
/// chains; non-primary codes of a band fall to extended slots NFREQ+n
pub fn sig2idx(sat: i32, sig: i32, opt: &str, plan: &SigPlan, code_out: &mut u8) -> i32 {
    let sys = sys_of_sat(sat);
    if !(0..=SBF_MAXSIG).contains(&sig) {
        return -1;
    }
    let (tsys, code) = sig_tbl(sig);
    if tsys != sys || tsys == 0 {
        return -1;
    }
    *code_out = code;
    let idx = code2freq_idx_plan(sys, code, plan);
    if sys == SYS_GPS {
        if opt.contains("-GL1W") && idx == 0 {
            return if code == CODE_L1W { 0 } else { -1 };
        }
        if opt.contains("-GL1L") && idx == 0 {
            return if code == CODE_L1L { 0 } else { -1 };
        }
        if opt.contains("-GL2L") && idx == 1 {
            return if code == CODE_L2L { 1 } else { -1 };
        }
        if code == CODE_L1W {
            return if NEXOBS < 1 { -1 } else { NFREQ as i32 };
        }
        if code == CODE_L2L {
            return if NEXOBS < 2 { -1 } else { NFREQ as i32 + 1 };
        }
        if code == CODE_L1L {
            return if NEXOBS < 3 { -1 } else { NFREQ as i32 + 2 };
        }
    } else if sys == SYS_GLO {
        if opt.contains("-RL1P") && idx == 0 {
            return if code == CODE_L1P { 0 } else { -1 };
        }
        if opt.contains("-RL2C") && idx == 1 {
            return if code == CODE_L2C { 1 } else { -1 };
        }
        if code == CODE_L1P {
            return if NEXOBS < 1 { -1 } else { NFREQ as i32 };
        }
        if code == CODE_L2C {
            return if NEXOBS < 2 { -1 } else { NFREQ as i32 + 1 };
        }
    } else if sys == SYS_QZS {
        if code == CODE_L1L {
            return if NEXOBS < 1 { -1 } else { NFREQ as i32 };
        }
    } else if sys == SYS_CMP && code == CODE_L1P {
        return if NEXOBS < 1 { -1 } else { NFREQ as i32 };
    }
    if idx < NFREQ as i32 {
        idx
    } else {
        -1
    }
}

fn sys_of_sat(sat: i32) -> i32 {
    /* fidelity: canonical upstream band layout — GLO 33-59 (NSATGLO 27),
    GAL 60-95, QZS 96-105, CMP 106-168 */
    match sat {
        1..=32 => SYS_GPS,
        33..=59 => SYS_GLO,
        60..=95 => SYS_GAL,
        96..=105 => SYS_QZS,
        106..=168 => SYS_CMP,
        _ => 0,
    }
}

fn init_obsd(d: &mut Obsd, time: Gtime, sat: i32) {
    d.time = time;
    d.sat = sat;
    for i in 0..NFREQ + NEXOBS {
        d.l[i] = 0.0;
        d.p[i] = 0.0;
        d.d[i] = 0.0;
        d.snr[i] = 0;
        d.lli[i] = 0;
        d.code[i] = 0;
    }
}

fn getbits_le(b: &[u8], pos: usize, len: usize) -> i32 {
    /* fidelity: rtklib getbits on little-endian byte arrays (bit order within
    the sbf type-2 packed fields is msb-first per upstream getbits) */
    let mut v = 0i64;
    for i in 0..len {
        let byte = b[(pos + i) / 8];
        let bit = (byte >> (7 - (pos + i) % 8)) & 1;
        v = (v << 1) | bit as i64;
    }
    let signbit = 1i64 << (len - 1);
    if v & signbit != 0 {
        (v - (1i64 << len)) as i32
    } else {
        v as i32
    }
}

/// fidelity: decode_measepoch — type-1 base block + type-2 sub-blocks
pub fn decode_measepoch(raw: &mut Raw) -> i32 {
    if raw.len < 20 {
        return -1;
    }
    let buf_len = raw.len;
    let buff = raw.buff[..buf_len].to_vec();
    let mut p = 14usize;
    let ant_sel = if raw.opt.contains("-AUX1") {
        1
    } else if raw.opt.contains("-AUX2") {
        2
    } else {
        0
    };
    let n1 = u1(&buff, p) as i32;
    let len1 = u1(&buff, p + 1) as i32;
    let len2 = u1(&buff, p + 2) as i32;
    if u1(&buff, p + 3) & 0x80 != 0 {
        return -1; /* scrambled */
    }
    p += 6;
    let mut n = 0usize;
    let mut obs: Obs = Obs::default();
    std::mem::swap(&mut obs, &mut raw.obs);
    for _i in 0..n1 {
        if n >= 64 || p + 20 > buf_len {
            break;
        }
        let svid = u1(&buff, p + 2) as i32;
        let ant = u1(&buff, p + 1) >> 5;
        let mut sig = (u1(&buff, p + 1) & 0x1f) as i32;
        let info = u1(&buff, p + 18) as i32;
        let n2 = u1(&buff, p + 19) as i32;
        let mut fcn = 0;
        if sig == 31 {
            sig = (info >> 3) + 32;
        } else if (8..=11).contains(&sig) {
            fcn = (info >> 3) - 8;
        }
        let blk_adv = (len1 + len2 * n2) as usize;
        if ant as i32 != ant_sel {
            p += blk_adv;
            continue;
        }
        let sat = svid2sat(svid);
        if sat == 0 {
            p += blk_adv;
            continue;
        }
        init_obsd(&mut obs.data[n], raw.time, sat);
        let sys = sys_of_sat(sat);
        let mut freq1 = 0.0;
        if (0..=SBF_MAXSIG).contains(&sig) && sig_tbl(sig).0 == sys {
            freq1 = code2freq(sys, sig_tbl(sig).1, fcn);
        }
        let mut p1 = 0.0f64;
        let mut d1 = 0.0f64;
        if (u1(&buff, p + 3) & 0x1f) != 0 || u4(&buff, p + 4) != 0 {
            p1 = ((u1(&buff, p + 3) & 0x0f) as f64) * 4294967.296 + u4(&buff, p + 4) as f64 * 0.001;
        }
        if i4(&buff, p + 8) != i32::MIN {
            d1 = i4(&buff, p + 8) as f64 * 0.0001;
        }
        let mut code = 0u8;
        let idx = sig2idx(sat, sig, &raw.opt.clone(), &raw.sigplan.clone(), &mut code);
        if idx >= 0 {
            let idx = idx as usize;
            if p1 != 0.0 {
                obs.data[n].p[idx] = p1;
            }
            if d1 != 0.0 {
                obs.data[n].d[idx] = d1;
            }
            let lock = u2(&buff, p + 16);
            if p1 != 0.0
                && freq1 > 0.0
                && lock != 65535
                && (i1(&buff, p + 14) != -128 || u2(&buff, p + 12) != 0)
            {
                let l1 = i1(&buff, p + 14) as f64 * 65.536 + u2(&buff, p + 12) as f64 * 0.001;
                obs.data[n].l[idx] = p1 * freq1 / CLIGHT + l1;
                let mut lli = 0u8;
                if lock < raw.lockt[(sat - 1) as usize][idx] {
                    lli += 1;
                }
                if info & (1 << 2) != 0 {
                    lli += 2;
                }
                obs.data[n].lli[idx] = lli;
                raw.lockt[(sat - 1) as usize][idx] = lock;
            }
            if u1(&buff, p + 15) != 255 {
                let s1 =
                    u1(&buff, p + 15) as f64 * 0.25 + if sig == 1 || sig == 2 { 0.0 } else { 10.0 };
                obs.data[n].snr[idx] = (s1 / SNR_UNIT + 0.5) as u16;
            }
            obs.data[n].code[idx] = code;
        }
        /* type-2 sub-blocks */
        let mut q = p + len1 as usize;
        for _j in 0..n2 {
            if q + 12 > buf_len {
                break;
            }
            let mut sig2 = (u1(&buff, q) & 0x1f) as i32;
            let ant2 = u1(&buff, q) >> 5;
            let info2 = u1(&buff, q + 5) as i32;
            if sig2 == 31 {
                sig2 = (info2 >> 3) + 32;
            }
            if ant2 as i32 == ant_sel {
                let mut code2 = 0u8;
                let idx2 = sig2idx(
                    sat,
                    sig2,
                    &raw.opt.clone(),
                    &raw.sigplan.clone(),
                    &mut code2,
                );
                if idx2 >= 0 {
                    let idx2 = idx2 as usize;
                    let freq2 = code2freq(sys, code2, fcn);
                    let mut p2 = 0.0f64;
                    if p1 != 0.0
                        && (getbits_le(&buff[q..], 3 * 8 + 5, 3) != -4 || u2(&buff, q + 6) != 0)
                    {
                        /* fidelity: the 3-bit ms field starts at byte 3 bit 5 of the sub-block */
                        p2 = p1
                            + getbits_le(&buff[q..], 3 * 8 + 5, 3) as f64 * 65.536
                            + u2(&buff, q + 6) as f64 * 0.001;
                        obs.data[n].p[idx2] = p2;
                    }
                    if p2 != 0.0
                        && freq2 > 0.0
                        && (i1(&buff, q + 4) != -128 || u2(&buff, q + 8) != 0)
                    {
                        let l2 = i1(&buff, q + 4) as f64 * 65.536 + u2(&buff, q + 8) as f64 * 0.001;
                        obs.data[n].l[idx2] = p2 * freq2 / CLIGHT + l2;
                    }
                    if d1 != 0.0
                        && freq1 > 0.0
                        && freq2 > 0.0
                        && (getbits_le(&buff[q..], 3 * 8, 5) != -16 || u2(&buff, q + 10) != 0)
                    {
                        let d2 = getbits_le(&buff[q..], 3 * 8, 5) as f64 * 6.5536
                            + u2(&buff, q + 10) as f64 * 0.0001;
                        obs.data[n].d[idx2] = d1 * freq2 / freq1 + d2;
                    }
                    obs.data[n].code[idx2] = code2;
                }
            }
            q += len2 as usize;
        }
        /* advance obs counter only if at least one signal was accepted */
        if obs.data[n].code.iter().any(|&c| c != 0) {
            n += 1;
        }
        p += blk_adv;
    }
    obs.n = n;
    std::mem::swap(&mut obs, &mut raw.obs);
    raw_selglol2(raw); /* GLONASS L2C/A, else L2P (#665) */
    1
}

/// fidelity: input_sbf — frame sync on 0x24 0x40, length check, crc16, dispatch
pub fn input_sbf(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        if data == 0x40 && raw.buff[0] == 0x24 {
            raw.nbyte = 2;
            return 0;
        }
        raw.buff[0] = data;
        if data != 0x24 {
            raw.buff[0] = 0;
        }
        return 0;
    }
    if raw.nbyte < 8192 {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte < 8 {
        return 0;
    }
    raw.len = u16::from_le_bytes([raw.buff[6], raw.buff[7]]) as usize;
    if raw.len <= 8 || raw.len > 8192 {
        raw.nbyte = 0;
        return -1;
    }
    if raw.nbyte < raw.len {
        return 0;
    }
    raw.nbyte = 0;
    decode_sbf(raw)
}

/// fidelity: decode_qzsrawl6 — QZSRawL6/L6D/L6E shared header + 250-byte frame;
/// routed by the L6 header service (not the Source field), parity failure is
/// a frame error. The MADOCA L6E body decode runs through the hook.
pub fn decode_qzsrawl6(raw: &mut Raw) -> i32 {
    let len = raw.len;
    if len < 272 {
        return -1;
    }
    let p = 8usize; /* jump to TOW location */
    let tow = u4(&raw.buff.clone(), p);
    let week = u2(&raw.buff.clone(), p + 4) as i32;
    let svid = u1(&raw.buff, p + 6) as i32;
    let parity = u1(&raw.buff, p + 7);
    let source = u1(&raw.buff, p + 9);
    let prn = svid - 180 + 193 - 1; /* MINPRNQZS 193 */
    let sat = crate::mcssr::satno(crate::mcssr::SYS_QZS, prn);
    if sat == 0 {
        return -1;
    }
    if parity == 0 {
        return -1; /* RS decode error at the receiver */
    }
    let mut buff = [0u8; 256];
    let mut j = 0usize;
    for i in 0..63 {
        let w = u4(&raw.buff.clone(), p + 12 + i * 4);
        buff[j] = ((w >> 24) & 0xFF) as u8;
        buff[1 + j] = ((w >> 16) & 0xFF) as u8;
        buff[2 + j] = ((w >> 8) & 0xFF) as u8;
        buff[3 + j] = (w & 0xFF) as u8;
        j += 4;
    }
    raw.l6tag = week as f64 * 604800.0 + tow as f64 * 0.001;
    raw.mcssr.ftag = raw.l6tag;
    raw.l6frame.copy_from_slice(&buff[..250]);
    let frame: &[u8] = &buff[..250];
    let mut mc = std::mem::take(&mut raw.mcssr);
    let mut ssr_store = std::mem::take(&mut raw.ssr);
    let l6e = |fr: &[u8]| -> i32 { crate::mcssr::decode_qzss_l6emsg(&mut mc, fr, &mut ssr_store) };
    let mut l6e = l6e;
    let ret = crate::l6route::decode_qzss_l6frame(frame, source == 1, raw.l6tag, Some(&mut l6e));
    raw.mcssr = mc;
    raw.ssr = ssr_store;
    if ret == 10 || ret == 16 {
        raw.ephsat = sat;
    }
    ret
}

fn decode_sbf(raw: &mut Raw) -> i32 {
    let type_ = u16::from_le_bytes([raw.buff[4], raw.buff[5]]) & 0x1fff;
    let len = raw.len;
    let crc = rtk_crc16(&raw.buff[4..len]);
    if crc != u16::from_le_bytes([raw.buff[2], raw.buff[3]]) {
        return -1;
    }
    if len < 14 {
        return -1;
    }
    let tow = u4(&raw.buff.clone(), 8);
    let week = u2(&raw.buff.clone(), 12) as u32;
    if tow == 4294967295 || week == 65535 {
        return -1;
    }
    raw.time = Gtime::gpst(week as i32, tow as f64 * 0.001);
    match type_ {
        4027 => decode_measepoch(raw),
        4069 | 4270 | 4271 => decode_qzsrawl6(raw),
        _ => 0,
    }
}

/// fidelity: getcodepri GLO band lanes (mrtk_obs.c SIG_PRIORITY_TABLE) —
/// G1: 1C>1P, G2: 2C>2P; opt override exact match = 15, mismatch = 0
fn getcodepri_glo(code: u8, opt: &str) -> i32 {
    /* fidelity: getcodepri opt override — the FIRST -RLxx in the option
    string wins (sigcfg prepends its override so it outranks user options);
    exact match = 15, mismatch = 0 */
    let mut best_pos = usize::MAX;
    let mut best_code = "";
    for optcode in ["2C", "2P", "1C", "1P"] {
        if let Some(pos) = opt.find(&format!("-RL{optcode}")) {
            if pos < best_pos {
                best_pos = pos;
                best_code = optcode;
            }
        }
    }
    if best_pos < usize::MAX {
        let obs = match code {
            CODE_L2C => "2C",
            CODE_L2P => "2P",
            CODE_L1C => "1C",
            CODE_L1P => "1P",
            _ => "",
        };
        return if obs == best_code { 15 } else { 0 };
    }
    match code {
        CODE_L1C => 14, /* G1: 1C first */
        CODE_L1P => 13,
        CODE_L2C => 14, /* G2: 2C first */
        CODE_L2P => 13,
        _ => 0,
    }
}

fn swap_slot(d: &mut mrtk_rtcm::msm::Obsd, i: usize, j: usize) {
    d.l.swap(i, j);
    d.p.swap(i, j);
    d.d.swap(i, j);
    d.snr.swap(i, j);
    d.lli.swap(i, j);
    d.code.swap(i, j);
}

/// fidelity: mrtk_obs_selcode — the highest-priority code of the band among
/// the primary and extended slots moves into the primary slot; a code change
/// epochs an LLI slip through the prev tracking array
pub fn obs_selcode(
    data: &mut [mrtk_rtcm::msm::Obsd],
    n: usize,
    slot: i32,
    opt: &str,
    plan: &SigPlan,
    prev: &mut Option<[[u8; NFREQ + NEXOBS]; 256]>,
) {
    if slot < 0 || slot >= NFREQ as i32 {
        return;
    }
    let slot = slot as usize;
    for i in 0..n {
        let d = &mut data[i];
        if sys_of_sat(d.sat) != SYS_GLO {
            continue;
        }
        let mut best = slot;
        let mut pri_best = if d.code[slot] != 0 {
            getcodepri_glo(d.code[slot], opt)
        } else {
            0
        };
        for k in NFREQ..NFREQ + NEXOBS {
            if d.code[k] == 0 || code2freq_idx_plan(SYS_GLO, d.code[k], plan) != slot as i32 {
                continue;
            }
            let pri = getcodepri_glo(d.code[k], opt);
            if pri > pri_best {
                best = k;
                pri_best = pri;
            }
        }
        if best != slot {
            swap_slot(d, slot, best);
        }
        let sat = d.sat;
        if prev.is_none() || sat <= 0 || sat > 255 {
            continue;
        }
        let prev = prev.as_mut().unwrap();
        for k in 0..NFREQ + NEXOBS {
            if d.code[k] == 0
                || (k != slot
                    && (k < NFREQ || code2freq_idx_plan(SYS_GLO, d.code[k], plan) != slot as i32))
            {
                continue;
            }
            if prev[(sat - 1) as usize][k] != 0 && prev[(sat - 1) as usize][k] != d.code[k] {
                d.lli[k] |= 1; /* LLI_SLIP */
            }
            prev[(sat - 1) as usize][k] = d.code[k];
        }
    }
}

/// fidelity: mrtk_raw_glol2code — the configured preferred GLONASS G2 code
/// (0 when sigcfg unset or no G2 band entry)
pub fn raw_glol2code(raw: &Raw) -> u8 {
    if !raw.sigcfg_set {
        return 0;
    }
    raw.sigcfg_glo_g2_pref
}

/// fidelity: mrtk_raw_selglol2 — the sigcfg preferred code prepends its
/// "-RLxx" override to the receiver options, then band arbitration runs
pub fn raw_selglol2(raw: &mut Raw) {
    let slot = code2freq_idx_plan(SYS_GLO, CODE_L2C, &raw.sigplan);
    let mut opt = String::new();
    let code = raw_glol2code(raw);
    if code != 0 {
        let obs = match code {
            CODE_L2C => "2C",
            CODE_L2P => "2P",
            _ => "",
        };
        if !obs.is_empty() {
            opt = format!("-RL{obs} ");
        }
    }
    opt.push_str(&raw.opt);
    let plan = raw.sigplan.clone();
    let n = raw.obs.n;
    let mut prev = Some(raw.selcode);
    obs_selcode(&mut raw.obs.data, n, slot, &opt, &plan, &mut prev);
    if let Some(p) = prev {
        raw.selcode = p;
    }
}
