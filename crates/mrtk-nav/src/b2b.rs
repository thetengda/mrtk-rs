//! fidelity: mrtk_b2b.c — BeiDou PPP-B2b correction decoder: MT1 mask, MT2
//! orbit, MT3 code bias, MT4 clock, MT5 URAI, MT6/MT7 combinations. GEO source
//! stream locking, IOD-SSR consistency gating, CRC-24Q over 462 bits

use crate::bds::is_bdsgeo;
use crate::has::{Ssr, MAXCODE};
use mrtk_core::time::Gtime;

pub const B2B_CRC_BITS: usize = 462;
pub const B2B_MT_MASK: u32 = 1;
pub const B2B_MT_ORBIT: u32 = 2;
pub const B2B_MT_CBIAS: u32 = 3;
pub const B2B_MT_CLOCK: u32 = 4;
pub const B2B_MT_URAI: u32 = 5;
pub const B2B_MT_COMB1: u32 = 6;
pub const B2B_MT_COMB2: u32 = 7;
pub const B2B_MT_NULL: u32 = 63;
pub const B2B_MASK_BITS: usize = 255;
pub const B2B_UDI_ORBIT: f64 = 96.0;
pub const B2B_UDI_CLOCK: f64 = 12.0;
pub const B2B_UDI_CBIAS: f64 = 86400.0;
pub const B2B_SRC_TIMEOUT: f64 = 10.0;
pub const SSR_VENDOR_B2B: i32 = 2;
pub const MAXSAT: usize = 231;

const SYS_GPS: i32 = 1;
const SYS_GLO: i32 = 4;
const SYS_GAL: i32 = 8;
const SYS_CMP: i32 = 32;
const SYS_NONE: i32 = 0;

/* obs codes — authoritative OBSCODES indices */
const CODE_NONE: u8 = 0;
const CODE_L1C: u8 = 1;
const CODE_L1P: u8 = 2;
const CODE_L1D: u8 = 56;
const CODE_L1X: u8 = 12;
const CODE_L1L: u8 = 8;
const CODE_L1B: u8 = 11;
const CODE_L2I: u8 = 40;
const CODE_L2C: u8 = 14;
const CODE_L2L: u8 = 17;
const CODE_L2X: u8 = 18;
const CODE_L5D: u8 = 57;
const CODE_L5I: u8 = 24;
const CODE_L5Q: u8 = 25;
const CODE_L5X: u8 = 26;
const CODE_L5P: u8 = 58;
const CODE_L6I: u8 = 42;
const CODE_L6C: u8 = 32;
const CODE_L7D: u8 = 61;
const CODE_L7I: u8 = 27;
const CODE_L7P: u8 = 62;
const CODE_L7Q: u8 = 28;

/// fidelity: b2b_sig_* tables ([1] Table 6-5)
pub const B2B_SIG_BDS: [u8; 16] = [
    CODE_L2I, CODE_L1D, CODE_L1P, CODE_NONE, CODE_L5D, CODE_L5P, CODE_NONE, CODE_L7D, CODE_L7P,
    CODE_NONE, CODE_NONE, CODE_NONE, CODE_L6I, CODE_NONE, CODE_NONE, CODE_NONE,
];
pub const B2B_SIG_GPS: [u8; 16] = [
    CODE_L1C, CODE_L1P, CODE_NONE, CODE_NONE, CODE_L1L, CODE_L1X, CODE_NONE, CODE_L2L, CODE_L2X,
    CODE_NONE, CODE_NONE, CODE_L5I, CODE_L5Q, CODE_L5X, CODE_NONE, CODE_NONE,
];
pub const B2B_SIG_GAL: [u8; 16] = [
    CODE_NONE, CODE_L1B, CODE_L1C, CODE_NONE, CODE_L5Q, CODE_L5I, CODE_NONE, CODE_L7I, CODE_L7Q,
    CODE_NONE, CODE_NONE, CODE_L6C, CODE_NONE, CODE_NONE, CODE_NONE, CODE_NONE,
];
pub const B2B_SIG_GLO: [u8; 16] = [
    CODE_L1C, CODE_L1P, CODE_L2C, CODE_NONE, CODE_NONE, CODE_NONE, CODE_NONE, CODE_NONE, CODE_NONE,
    CODE_NONE, CODE_NONE, CODE_NONE, CODE_NONE, CODE_NONE, CODE_NONE, CODE_NONE,
];

fn getbitu(buff: &[u8], pos: usize, len: usize) -> u32 {
    let mut bits = 0u32;
    for i in pos..pos + len {
        let b = if i / 8 < buff.len() {
            (buff[i / 8] >> (7 - i % 8)) & 1
        } else {
            0
        };
        bits = (bits << 1) | (b as u32);
    }
    bits
}
fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let bits = getbitu(buff, pos, len);
    if len < 32 && (bits >> (len - 1)) & 1 != 0 {
        (bits | (!0u32 << len)) as i32
    } else {
        bits as i32
    }
}

/// fidelity: b2b_crc24q — CRC-24Q over the leading nbits of a MSB-first string
pub fn b2b_crc24q(buff: &[u8], nbits: usize) -> u32 {
    let mut crc = 0u32;
    for i in 0..nbits {
        crc ^= getbitu(buff, i, 1) << 23;
        crc = (if crc & 0x800000 != 0 {
            (crc << 1) ^ 0x1864CFB
        } else {
            crc << 1
        }) & 0xFFFFFF;
    }
    crc
}

fn b2b_bits_ok(i: usize, n: usize) -> bool {
    i + n <= B2B_CRC_BITS
}

/// fidelity: b2b_invalid — signed field invalid encodings
fn b2b_invalid(v: i32, nbits: u32) -> bool {
    let lim = 1i32 << (nbits - 1);
    v == -lim || v == -(lim - 1)
}

/// fidelity: satsys bands — canonical layout (GLO 33-59/GAL 60-95/QZS 96-105/CMP 106-168)
pub fn satsys(sat: i32) -> i32 {
    match sat {
        1..=32 => SYS_GPS,
        33..=59 => SYS_GLO,
        60..=95 => SYS_GAL,
        106..=168 => SYS_CMP,
        _ => SYS_NONE,
    }
}

/// fidelity: satno canonical bands
#[allow(clippy::collapsible_if, clippy::collapsible_match)]
pub fn satno(sys: i32, prn: i32) -> i32 {
    match sys {
        SYS_GPS => {
            if (1..=32).contains(&prn) {
                prn
            } else {
                0
            }
        }
        SYS_GLO => {
            if (1..=27).contains(&prn) {
                33 + prn - 1
            } else {
                0
            }
        }
        SYS_GAL => {
            if (1..=36).contains(&prn) {
                60 + prn - 1
            } else {
                0
            }
        }
        SYS_CMP => {
            if (1..=63).contains(&prn) {
                105 + prn
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// fidelity: b2b_slot2sat — mask slot (1-255) -> satno ([1] Table 6-2)
pub fn b2b_slot2sat(slot: i32) -> i32 {
    if (1..=63).contains(&slot) {
        satno(SYS_CMP, slot)
    } else if (64..=100).contains(&slot) {
        satno(SYS_GPS, slot - 63)
    } else if (101..=137).contains(&slot) {
        satno(SYS_GAL, slot - 100)
    } else if (138..=174).contains(&slot) {
        satno(SYS_GLO, slot - 137)
    } else {
        0
    }
}

/// fidelity: b2b_iodn2iode — IODN -> broadcast IODE for seleph matching
fn b2b_iodn2iode(sys: i32, iodn: i32) -> i32 {
    if sys == SYS_GPS || sys == SYS_CMP {
        iodn & 0xFF
    } else {
        iodn
    }
}

/// fidelity: b2b_epoch_time — time of applicability from the 17-bit BDT
/// seconds-of-day field, day-rollover resolved against the reception time
pub fn b2b_epoch_time(time: Gtime, tod: i32) -> Gtime {
    let bdt = time.gpst2bdt();
    let (week, tow) = bdt.time2bdt();
    let sod = tow % 86400.0;
    let mut dt = tod as f64 - sod;
    if dt < -43200.0 {
        dt += 86400.0;
    } else if dt > 43200.0 {
        dt -= 86400.0;
    }
    Gtime::bdt(week, tow + dt).bdt2gpst()
}

/// decode the common per-type header — returns (next_i, t0, iodssr) or None
fn decode_b2b_head(msg: &[u8], mut i: usize, time: Gtime) -> Option<(usize, Gtime, i32)> {
    if !b2b_bits_ok(i, 23) {
        return None;
    }
    let tod = getbitu(msg, i, 17) as i32;
    i += 17;
    i += 4; /* Reserved */
    let iodssr = getbitu(msg, i, 2) as i32;
    i += 2;
    if tod > 86399 {
        return None;
    }
    Some((i, b2b_epoch_time(time, tod), iodssr))
}

pub struct B2bMask {
    pub valid: bool,
    pub iodp: i32,
    pub nsat: usize,
    pub sat: [i32; B2B_MASK_BITS],
}

impl Default for B2bMask {
    fn default() -> Self {
        B2bMask {
            valid: false,
            iodp: 0,
            nsat: 0,
            sat: [0; B2B_MASK_BITS],
        }
    }
}

pub struct B2b {
    pub src_prn: i32,
    pub src_time: Gtime,
    pub iodssr: i32,
    pub mask: B2bMask,
    pub ssr: Vec<Ssr>,
}

impl Default for B2b {
    fn default() -> Self {
        let mut ssr = vec![Ssr::default(); MAXSAT];
        for s in ssr.iter_mut() {
            s.vendor = SSR_VENDOR_B2B;
        }
        B2b {
            src_prn: 0,
            src_time: Gtime::default(),
            iodssr: -1,
            mask: B2bMask::default(),
            ssr,
        }
    }
}

/// fidelity: b2b_clear_corr — clear all staged corrections; returns count
fn b2b_clear_corr(b2b: &mut B2b) -> i32 {
    let mut n = 0;
    for ssr in b2b.ssr.iter_mut() {
        if ssr.t0[0].sec == 0 && ssr.t0[1].sec == 0 && ssr.t0[4].sec == 0 {
            continue;
        }
        ssr.t0[0] = Gtime::default();
        ssr.t0[1] = Gtime::default();
        ssr.t0[4] = Gtime::default();
        ssr.iod[0] = -1;
        ssr.iod[1] = -1;
        ssr.cbias = [0.0; MAXCODE];
        ssr.vcbias = [0; MAXCODE];
        ssr.update = 1;
        n += 1;
    }
    n
}

/// fidelity: decode_b2b_mask — MT1
fn decode_b2b_mask(b2b: &mut B2b, msg: &[u8], i: usize, time: Gtime) -> i32 {
    let Some((mut i, _t0, iodssr)) = decode_b2b_head(msg, i, time) else {
        return -1;
    };
    if !b2b_bits_ok(i, 4 + B2B_MASK_BITS) {
        return -1;
    }
    let iodp = getbitu(msg, i, 4) as i32;
    i += 4;
    /* rebuilding the compressed satellite list is idempotent */
    let mut m = B2bMask::default();
    let mut nsat = 0usize;
    for k in 0..B2B_MASK_BITS {
        if getbitu(msg, i + k, 1) == 0 {
            continue;
        }
        if nsat >= B2B_MASK_BITS {
            break;
        }
        m.sat[nsat] = b2b_slot2sat(k as i32 + 1);
        nsat += 1;
    }
    m.iodp = iodp;
    m.nsat = nsat;
    m.valid = true;
    b2b.mask = m;
    let mut cleared = 0;
    if b2b.iodssr >= 0 && iodssr != b2b.iodssr {
        cleared = b2b_clear_corr(b2b);
    }
    b2b.iodssr = iodssr;
    if cleared != 0 {
        10
    } else {
        0
    }
}

/// fidelity: decode_b2b_orb_sat — one 69-bit orbit-correction block
fn decode_b2b_orb_sat(b2b: &mut B2b, msg: &[u8], mut i: usize, t0: Gtime) -> Option<usize> {
    if !b2b_bits_ok(i, 69) {
        return None;
    }
    let slot = getbitu(msg, i, 9) as i32;
    i += 9;
    let iodn = getbitu(msg, i, 10) as i32;
    i += 10;
    let iodcorr = getbitu(msg, i, 3) as i32;
    i += 3;
    let dr = getbits(msg, i, 15);
    i += 15;
    let da = getbits(msg, i, 13);
    i += 13;
    let dc = getbits(msg, i, 13);
    i += 13;
    let ucls = getbitu(msg, i, 3) as i32;
    i += 3;
    let uval = getbitu(msg, i, 3) as i32;
    i += 3;
    let sat = b2b_slot2sat(slot);
    if sat == 0 {
        return Some(i); /* slot 0 = unused filler entry, or unsupported slot */
    }
    let sys = satsys(sat);
    let ssr = &mut b2b.ssr[(sat - 1) as usize];
    if b2b_invalid(dr, 15) || b2b_invalid(da, 13) || b2b_invalid(dc, 13) {
        /* orbit correction unavailable -> clear so satpos_ssr rejects the sat */
        ssr.t0[0] = Gtime::default();
        ssr.update = 1;
        return Some(i);
    }
    /* sign convention: [1] Eq. 7-5 X_orbit = X_broadcast - [e_r e_a e_c]*dO —
    satpos_ssr subtracts the correction vector */
    ssr.deph[0] = dr as f64 * 0.0016;
    ssr.deph[1] = da as f64 * 0.0064;
    ssr.deph[2] = dc as f64 * 0.0064;
    ssr.ddeph = [0.0; 3];
    ssr.iode = b2b_iodn2iode(sys, iodn);
    /* the orbit block owns iod[0]/t0[0] only; the clock messages own [1] */
    ssr.iod[0] = iodcorr;
    ssr.t0[0] = t0;
    ssr.udi[0] = B2B_UDI_ORBIT;
    ssr.ura = (ucls << 3) | uval;
    ssr.update = 1;
    Some(i)
}

/// fidelity: store_b2b_clk_sat — one clock correction
fn store_b2b_clk_sat(b2b: &mut B2b, sat: i32, iodcorr: i32, c0: i32, t0: Gtime) {
    if sat == 0 {
        return;
    }
    let ssr = &mut b2b.ssr[(sat - 1) as usize];
    if b2b_invalid(c0, 15) {
        ssr.t0[1] = Gtime::default();
        ssr.update = 1;
        return;
    }
    /* sign convention: [1] Eq. 7-10 t_sat = t_broadcast - C0/c; satpos_ssr adds
    dclk/c so the stored value is negated here */
    ssr.dclk[0] = -c0 as f64 * 0.0016;
    ssr.dclk[1] = 0.0;
    ssr.dclk[2] = 0.0;
    ssr.hrclk = 0.0;
    ssr.iod[1] = iodcorr;
    ssr.t0[1] = t0;
    ssr.udi[1] = B2B_UDI_CLOCK;
    ssr.update = 1;
}

/// fidelity: decode_b2b_orbit — MT2
fn decode_b2b_orbit(b2b: &mut B2b, msg: &[u8], i: usize, time: Gtime) -> i32 {
    let Some((mut i, t0, iodssr)) = decode_b2b_head(msg, i, time) else {
        return -1;
    };
    if b2b.iodssr < 0 || iodssr != b2b.iodssr {
        return 0; /* configuration mismatch: unusable until a matching MT1 */
    }
    for _ in 0..6 {
        match decode_b2b_orb_sat(b2b, msg, i, t0) {
            Some(ni) => i = ni,
            None => return -1,
        }
    }
    10
}

/// fidelity: decode_b2b_cbias — MT3
fn decode_b2b_cbias(b2b: &mut B2b, msg: &[u8], i: usize, time: Gtime) -> i32 {
    let Some((mut i, t0, iodssr)) = decode_b2b_head(msg, i, time) else {
        return -1;
    };
    if b2b.iodssr < 0 || iodssr != b2b.iodssr {
        return 0;
    }
    if !b2b_bits_ok(i, 5) {
        return -1;
    }
    let nsat = getbitu(msg, i, 5) as usize;
    i += 5;
    let mut updated = false;
    for _ in 0..nsat {
        if !b2b_bits_ok(i, 13) {
            return -1;
        }
        let slot = getbitu(msg, i, 9) as i32;
        i += 9;
        let ncb = getbitu(msg, i, 4) as usize;
        i += 4;
        let sat = b2b_slot2sat(slot);
        let sys = satsys(sat);
        for _ in 0..ncb {
            if !b2b_bits_ok(i, 16) {
                return -1;
            }
            let mode = getbitu(msg, i, 4) as usize;
            i += 4;
            let dcb = getbits(msg, i, 12);
            i += 12;
            if sat == 0 {
                continue;
            }
            let code = match sys {
                SYS_CMP => B2B_SIG_BDS[mode],
                SYS_GPS => B2B_SIG_GPS[mode],
                SYS_GAL => B2B_SIG_GAL[mode],
                SYS_GLO => B2B_SIG_GLO[mode],
                _ => CODE_NONE,
            };
            if code == CODE_NONE {
                continue;
            }
            let ssr = &mut b2b.ssr[(sat - 1) as usize];
            if b2b_invalid(dcb, 12) {
                /* bias withdrawn: corr_meas then drops the pseudorange */
                ssr.cbias[(code - 1) as usize] = 0.0;
                ssr.vcbias[(code - 1) as usize] = 0;
                ssr.update = 1;
                updated = true;
                continue;
            }
            /* sign convention: [1] Eq. 7-1 corrected = observed - DCB —
            corr_meas subtracts cbias so the stored value is negated */
            ssr.cbias[(code - 1) as usize] = (-dcb) as f32 * 0.017;
            ssr.vcbias[(code - 1) as usize] = 1;
            ssr.t0[4] = t0;
            ssr.udi[4] = B2B_UDI_CBIAS;
            ssr.update = 1;
            updated = true;
        }
    }
    if updated {
        10
    } else {
        0
    }
}

/// fidelity: decode_b2b_clock — MT4
fn decode_b2b_clock(b2b: &mut B2b, msg: &[u8], i: usize, time: Gtime) -> i32 {
    let Some((mut i, t0, iodssr)) = decode_b2b_head(msg, i, time) else {
        return -1;
    };
    if !b2b_bits_ok(i, 9 + 23 * 18) {
        return -1;
    }
    let iodp = getbitu(msg, i, 4) as i32;
    i += 4;
    let st1 = getbitu(msg, i, 5) as usize;
    i += 5;
    if b2b.iodssr < 0 || iodssr != b2b.iodssr {
        return 0;
    }
    if !b2b.mask.valid || iodp != b2b.mask.iodp {
        return 0; /* mask mismatch: satellite indexing undefined ([1] 6.2.2.2) */
    }
    for k in 0..23usize {
        let iodcorr = getbitu(msg, i, 3) as i32;
        i += 3;
        let c0 = getbits(msg, i, 15);
        i += 15;
        let idx = st1 * 23 + k;
        if idx >= b2b.mask.nsat {
            continue;
        }
        let sat = b2b.mask.sat[idx];
        store_b2b_clk_sat(b2b, sat, iodcorr, c0, t0);
    }
    10
}

/// fidelity: decode_b2b_urai — MT5
fn decode_b2b_urai(b2b: &mut B2b, msg: &[u8], i: usize, time: Gtime) -> i32 {
    let Some((mut i, _t0, iodssr)) = decode_b2b_head(msg, i, time) else {
        return -1;
    };
    if !b2b_bits_ok(i, 7 + 70 * 6) {
        return -1;
    }
    let iodp = getbitu(msg, i, 4) as i32;
    i += 4;
    let st2 = getbitu(msg, i, 3) as usize;
    i += 3;
    if b2b.iodssr < 0 || iodssr != b2b.iodssr {
        return 0;
    }
    if !b2b.mask.valid || iodp != b2b.mask.iodp {
        return 0;
    }
    for k in 0..70usize {
        let ucls = getbitu(msg, i, 3) as i32;
        i += 3;
        let uval = getbitu(msg, i, 3) as i32;
        i += 3;
        let idx = st2 * 70 + k;
        if idx >= b2b.mask.nsat {
            continue;
        }
        let sat = b2b.mask.sat[idx];
        if sat == 0 {
            continue;
        }
        b2b.ssr[(sat - 1) as usize].ura = (ucls << 3) | uval;
        /* URAI alone does not flag update: it rides along with orbit/clock */
    }
    0
}

/// fidelity: decode_b2b_comb1 — MT6
fn decode_b2b_comb1(b2b: &mut B2b, msg: &[u8], mut i: usize, time: Gtime) -> i32 {
    if !b2b_bits_ok(i, 8) {
        return -1;
    }
    let numc = getbitu(msg, i, 5) as usize;
    i += 5;
    let numo = getbitu(msg, i, 3) as usize;
    i += 3;
    let mut ret = 0;
    if numc > 0 {
        let Some((i2, t0, iodssr)) = decode_b2b_head(msg, i, time) else {
            return -1;
        };
        i = i2;
        if !b2b_bits_ok(i, 13 + numc * 18) {
            return -1;
        }
        let iodp = getbitu(msg, i, 4) as i32;
        i += 4;
        let slot_s = getbitu(msg, i, 9) as usize;
        i += 9;
        if b2b.iodssr >= 0 && iodssr == b2b.iodssr && b2b.mask.valid && iodp == b2b.mask.iodp {
            for k in 0..numc {
                let iodcorr = getbitu(msg, i, 3) as i32;
                i += 3;
                let c0 = getbits(msg, i, 15);
                i += 15;
                /* Slot_S is the 1-based position of the first satellite in the
                mask-compressed list */
                let idx = slot_s as i32 - 1 + k as i32;
                if idx < 0 || idx as usize >= b2b.mask.nsat {
                    continue;
                }
                store_b2b_clk_sat(b2b, b2b.mask.sat[idx as usize], iodcorr, c0, t0);
            }
            ret = 10;
        } else {
            i += numc * 18; /* skip clock run with stale IODP/IOD SSR */
        }
    }
    if numo > 0 {
        let Some((i2, t0, iodssr)) = decode_b2b_head(msg, i, time) else {
            return -1;
        };
        i = i2;
        if b2b.iodssr >= 0 && iodssr == b2b.iodssr {
            for _ in 0..numo {
                match decode_b2b_orb_sat(b2b, msg, i, t0) {
                    Some(ni) => i = ni,
                    None => return -1,
                }
            }
            ret = 10;
        }
    }
    ret
}

/// fidelity: decode_b2b_comb2 — MT7
fn decode_b2b_comb2(b2b: &mut B2b, msg: &[u8], mut i: usize, time: Gtime) -> i32 {
    if !b2b_bits_ok(i, 8) {
        return -1;
    }
    let numc = getbitu(msg, i, 5) as usize;
    i += 5;
    let numo = getbitu(msg, i, 3) as usize;
    i += 3;
    let mut ret = 0;
    if numc > 0 {
        let Some((i2, t0, iodssr)) = decode_b2b_head(msg, i, time) else {
            return -1;
        };
        i = i2;
        if !b2b_bits_ok(i, numc * 27) {
            return -1;
        }
        if b2b.iodssr >= 0 && iodssr == b2b.iodssr {
            for _ in 0..numc {
                let slot = getbitu(msg, i, 9) as i32;
                i += 9;
                let iodcorr = getbitu(msg, i, 3) as i32;
                i += 3;
                let c0 = getbits(msg, i, 15);
                i += 15;
                store_b2b_clk_sat(b2b, b2b_slot2sat(slot), iodcorr, c0, t0);
            }
            ret = 10;
        } else {
            i += numc * 27;
        }
    }
    if numo > 0 {
        let Some((i2, t0, iodssr)) = decode_b2b_head(msg, i, time) else {
            return -1;
        };
        i = i2;
        if b2b.iodssr >= 0 && iodssr == b2b.iodssr {
            for _ in 0..numo {
                match decode_b2b_orb_sat(b2b, msg, i, t0) {
                    Some(ni) => i = ni,
                    None => return -1,
                }
            }
            ret = 10;
        }
    }
    ret
}

/// fidelity: b2b_input_msg — CRC gate, GEO stream locking, MT dispatch.
/// Returns 10 corrections completed, 0 staged/dropped, -1 protocol errors
pub fn b2b_input_msg(b2b: &mut B2b, prn: i32, msg61: &[u8], time: Gtime) -> i32 {
    /* PPP-B2b SSR corrections are broadcast only by the BDS-3 GEO satellites */
    if !is_bdsgeo(prn) {
        return 0;
    }
    let mt = getbitu(msg61, 0, 6);
    if mt == B2B_MT_NULL {
        return 0;
    }
    if b2b_crc24q(msg61, B2B_CRC_BITS) != getbitu(msg61, B2B_CRC_BITS, 24) {
        return -1;
    }
    /* the GEOs do not all carry the same stream: lock onto one source and only
    switch after a silence timeout */
    if prn != b2b.src_prn {
        if b2b.src_prn != 0 && time.timediff(&b2b.src_time) <= B2B_SRC_TIMEOUT {
            return 0;
        }
        if mt != B2B_MT_MASK {
            return 0;
        }
        b2b.src_prn = prn;
    }
    b2b.src_time = time;
    match mt {
        B2B_MT_MASK => decode_b2b_mask(b2b, msg61, 6, time),
        B2B_MT_ORBIT => decode_b2b_orbit(b2b, msg61, 6, time),
        B2B_MT_CBIAS => decode_b2b_cbias(b2b, msg61, 6, time),
        B2B_MT_CLOCK => decode_b2b_clock(b2b, msg61, 6, time),
        B2B_MT_URAI => decode_b2b_urai(b2b, msg61, 6, time),
        B2B_MT_COMB1 => decode_b2b_comb1(b2b, msg61, 6, time),
        B2B_MT_COMB2 => decode_b2b_comb2(b2b, msg61, 6, time),
        _ => 0,
    }
}

/// fidelity: b2b_sel_biascode — bias code selection per system
pub fn b2b_sel_biascode(sys: i32, code: u8) -> u8 {
    const CODE_L1W: u8 = 3;
    const CODE_L1S: u8 = 7;
    const CODE_L2S: u8 = 16;
    const CODE_L2Q: u8 = 41;
    const CODE_L6X: u8 = 33;
    const CODE_L7X: u8 = 29;
    const CODE_L7Z: u8 = 63;
    const CODE_L6Q: u8 = 43;
    if sys == SYS_CMP {
        match code {
            CODE_L2I | CODE_L2Q | 18 => CODE_L2I, /* L2X=18 */
            CODE_L1D => CODE_L1D,
            CODE_L1P | CODE_L1X => CODE_L1P,
            CODE_L5D => CODE_L5D,
            CODE_L5P | CODE_L5X => CODE_L5P,
            CODE_L7D => CODE_L7D,
            CODE_L7P | CODE_L7Z => CODE_L7P,
            CODE_L6I | CODE_L6Q | CODE_L6X => CODE_L6I,
            _ => CODE_NONE,
        }
    } else if sys == SYS_GPS {
        match code {
            CODE_L1C => CODE_L1C,
            CODE_L1P | CODE_L1W => CODE_L1P,
            CODE_L1L => CODE_L1L,
            CODE_L1S | CODE_L1X => CODE_L1X,
            CODE_L2L => CODE_L2L,
            CODE_L2S | CODE_L2X => CODE_L2X,
            CODE_L5I => CODE_L5I,
            CODE_L5Q => CODE_L5Q,
            CODE_L5X => CODE_L5X,
            _ => CODE_NONE,
        }
    } else if sys == SYS_GAL {
        match code {
            CODE_L1B => CODE_L1B,
            CODE_L1C | CODE_L1X => CODE_L1C,
            CODE_L5I => CODE_L5I,
            CODE_L5Q | CODE_L5X => CODE_L5Q,
            CODE_L7I => CODE_L7I,
            CODE_L7Q | CODE_L7X => CODE_L7Q,
            CODE_L6C | CODE_L6X => CODE_L6C,
            _ => CODE_NONE,
        }
    } else if sys == SYS_GLO {
        match code {
            CODE_L1C => CODE_L1C,
            CODE_L1P => CODE_L1P,
            CODE_L2C => CODE_L2C,
            _ => CODE_NONE,
        }
    } else {
        CODE_NONE
    }
}
