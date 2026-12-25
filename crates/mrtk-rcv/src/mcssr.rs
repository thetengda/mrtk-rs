//! fidelity: mrtk_madoca.c — MADOCA-PPP L6E Compact-SSR decoder: multi-frame
//! message assembly with gap detection, ST1 mask / ST2 orbit / ST3 clock /
//! ST4 code bias / ST5 phase bias / ST7 URA. Corrections land in per-satellite
//! SSR slots keyed by the canonical satno layout.

use mrtk_core::time::Gtime;

pub const SYS_GPS: i32 = 0x01;
pub const SYS_GLO: i32 = 0x04;
pub const SYS_GAL: i32 = 0x08;
pub const SYS_QZS: i32 = 0x10;
pub const SYS_CMP: i32 = 0x20;
pub const SYS_NONE: i32 = 0;

pub const MAXSAT: usize = 231;
pub const MAXCODE: usize = 72;
pub const SSR_CH_NUM: usize = 2;

const L6DATA_BITS: usize = 1695;
const L6_HEADER_BITS: usize = 49;
const RTCM_MN_CSSR: u32 = 4073;
const MCSSR_BYTELEN: usize = 1060;
const MCSSR_ST_MASK: i32 = 1;
const MCSSR_ST_OC: i32 = 2;
const MCSSR_ST_CC: i32 = 3;
const MCSSR_ST_CB: i32 = 4;
const MCSSR_ST_PB: i32 = 5;
const MCSSR_ST_URA: i32 = 7;
const MCSSR_MAX_SYS: usize = 16;
const MCSSR_SYS_GPS: i32 = 0;
const MCSSR_SYS_GLO: i32 = 1;
const MCSSR_SYS_GAL: i32 = 2;
const MCSSR_SYS_BDS: i32 = 3;
const MCSSR_SYS_QZS: i32 = 4;
const MCSSR_SYS_BD3: i32 = 7;
const MCSSR_MAX_SATMASK: usize = 40;
const MCSSR_MAX_SIGMASK: usize = 16;
const MCSSR_INVALID_15BIT: i32 = -16384;
const MCSSR_INVALID_13BIT: i32 = -4096;
const MCSSR_INVALID_11BIT: i32 = -1024;
const MCSSR_MAX_PRN: i32 = 7;

pub const SSR_INVALID_CBIAS: f64 = -81.92;
pub const SSR_INVALID_PBIAS: f64 = -52.4288;

/// fidelity: ssrudint — SSR update intervals (s)
const SSRUDINT: [f64; 16] = [
    1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 240.0, 300.0, 600.0, 900.0, 1800.0, 3600.0,
    7200.0, 10800.0,
];

/* observation code numbers — canonical OBSCODES index+1 (mrtk_obs.c) */
pub const CODE_L1C: i32 = 1;
pub const CODE_L1P: i32 = 2;
pub const CODE_L1W: i32 = 3;
pub const CODE_L1S: i32 = 7;
pub const CODE_L1L: i32 = 8;
pub const CODE_L1E: i32 = 9;
pub const CODE_L1B: i32 = 11;
pub const CODE_L1X: i32 = 12;
pub const CODE_L2C: i32 = 14;
pub const CODE_L2S: i32 = 16;
pub const CODE_L2L: i32 = 17;
pub const CODE_L2X: i32 = 18;
pub const CODE_L2P: i32 = 19;
pub const CODE_L2W: i32 = 20;
pub const CODE_L2I: i32 = 40;
pub const CODE_L2Q: i32 = 41;
pub const CODE_L4A: i32 = 66;
pub const CODE_L4B: i32 = 67;
pub const CODE_L4X: i32 = 68;
pub const CODE_L5I: i32 = 24;
pub const CODE_L5Q: i32 = 25;
pub const CODE_L5X: i32 = 26;
pub const CODE_L6A: i32 = 30;
pub const CODE_L6B: i32 = 31;
pub const CODE_L6C: i32 = 32;
pub const CODE_L6I: i32 = 42;
pub const CODE_L6Q: i32 = 43;
pub const CODE_L6X: i32 = 33;
pub const CODE_L6S: i32 = 35;
pub const CODE_L6L: i32 = 36;
pub const CODE_L6E: i32 = 60;
pub const CODE_L3I: i32 = 44;
pub const CODE_L3Q: i32 = 45;
pub const CODE_L3X: i32 = 46;
pub const CODE_L7I: i32 = 27;
pub const CODE_L7Q: i32 = 28;
pub const CODE_L7X: i32 = 29;
pub const CODE_L7D: i32 = 61;
pub const CODE_L7P: i32 = 62;
pub const CODE_L7Z: i32 = 63;
pub const CODE_L8I: i32 = 37;
pub const CODE_L8Q: i32 = 38;
pub const CODE_L8X: i32 = 39;
pub const CODE_L5D: i32 = 57;
pub const CODE_L5P: i32 = 58;
pub const CODE_L1D: i32 = 56;

/// fidelity: cssr signal mask tables (Table 4.2.2-9)
const CSSR_SIG_GPS: [i32; 16] = [
    CODE_L1C, CODE_L1P, CODE_L1W, CODE_L1S, CODE_L1L, CODE_L1X, CODE_L2S, CODE_L2L, CODE_L2X,
    CODE_L2P, CODE_L2W, CODE_L5I, CODE_L5Q, CODE_L5X, 0, 0,
];
const CSSR_SIG_GLO: [i32; 16] = [
    CODE_L1C, CODE_L1P, CODE_L2C, CODE_L2P, CODE_L4A, CODE_L4B, CODE_L4X, CODE_L6A, CODE_L6B,
    CODE_L6X, CODE_L3I, CODE_L3Q, CODE_L3X, 0, 0, 0,
];
const CSSR_SIG_GAL: [i32; 16] = [
    CODE_L1B, CODE_L1C, CODE_L1X, CODE_L5I, CODE_L5Q, CODE_L5X, CODE_L7I, CODE_L7Q, CODE_L7X,
    CODE_L8I, CODE_L8Q, CODE_L8X, CODE_L6B, CODE_L6C, 0, 0,
];
const CSSR_SIG_BD2: [i32; 16] = [
    CODE_L2I, CODE_L2Q, CODE_L2X, CODE_L6I, CODE_L6Q, CODE_L6X, CODE_L7I, CODE_L7Q, CODE_L7X, 0, 0,
    0, 0, 0, 0, 0,
];
const CSSR_SIG_BD3: [i32; 16] = [
    CODE_L2I, CODE_L2Q, 0, CODE_L6I, CODE_L6Q, 0, CODE_L7D, CODE_L7P, CODE_L7Z, CODE_L1D, CODE_L1P,
    CODE_L1X, CODE_L5D, CODE_L5P, CODE_L5X, 0,
];
const CSSR_SIG_QZS: [i32; 16] = [
    CODE_L1C, CODE_L1S, CODE_L1L, CODE_L1X, CODE_L2S, CODE_L2L, CODE_L2X, CODE_L5I, CODE_L5Q,
    CODE_L5X, CODE_L6S, CODE_L6L, CODE_L6E, CODE_L1E, 0, 0,
];
const CSSR_SIG_RSV: [i32; 16] = [0; 16];

/// fidelity: framelen — frame count per subtype (-1 invalid)
const FRAMELEN: [i32; 16] = [-1, 5, -1, 3, 5, 5, -1, 3, -1, -1, -1, -1, -1, -1, -1, -1];

/// canonical satno — satellite band layout (GLO 33-59 / GAL 60-95 / QZS
/// 96-105 / CMP 106-168 / IRN 169-182 / SBS 183-221)
pub fn satno(sys: i32, prn: i32) -> i32 {
    if prn <= 0 {
        return 0;
    }
    match sys {
        SYS_GPS => {
            if prn <= 32 {
                prn
            } else {
                0
            }
        }
        SYS_GLO => {
            if prn <= 27 {
                32 + prn
            } else {
                0
            }
        }
        SYS_GAL => {
            if prn <= 36 {
                59 + prn
            } else {
                0
            }
        }
        SYS_QZS => {
            if (193..=202).contains(&prn) {
                96 + prn - 193
            } else {
                0
            }
        }
        SYS_CMP if prn <= 63 => 105 + prn,
        _ => 0,
    }
}

/// fidelity: satsys_bd2 (CMP band subset) — true when the satellite is BDS-3,
/// ie NOT in the configurable BDS-2 PRN set (default: everything is BDS-3)
pub fn satsys_is_cmp_generic(sat: i32) -> bool {
    if !(106..=168).contains(&sat) {
        return false;
    }
    let prn = sat - 105;
    !mrtk_nav::bds::is_bds2prn(prn)
}

/// fidelity: getbitu/getbits — MSB-first. Bits beyond the buffer read as zero:
/// the upstream message-scan loop reads past the assembly buffer into adjacent
/// struct memory (lenient UB); zero-fill reproduces the observed behavior since
/// no zero scan position can match the CSSR message number (ledger-noted)
pub fn getbitu(buff: &[u8], pos: usize, len: usize) -> u32 {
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

pub fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let bits = getbitu(buff, pos, len);
    if len < 32 && (bits >> (len - 1)) & 1 != 0 {
        (bits | (!0u32 << len)) as i32
    } else {
        bits as i32
    }
}

/// fidelity: ssr_t correction slots (subset consumed by the decoder)
#[derive(Clone)]
pub struct Ssr {
    pub t0: [Gtime; 6],
    pub udi: [f64; 6],
    pub iod: [i32; 6],
    pub iode: i32,
    pub deph: [f64; 3],
    pub ddeph: [f64; 3],
    pub dclk: [f64; 3],
    pub ura: i32,
    pub cbias: [f32; MAXCODE],
    pub pbias: [f32; MAXCODE],
    pub vcbias: [u8; MAXCODE],
    pub vpbias: [u8; MAXCODE],
    pub discnt: [i32; MAXCODE],
    pub yaw_ang: f64,
    pub yaw_rate: f64,
    pub update: i32,
}

impl Default for Ssr {
    fn default() -> Self {
        Ssr {
            t0: [Gtime::default(); 6],
            udi: [0.0; 6],
            iod: [0; 6],
            iode: 0,
            deph: [0.0; 3],
            ddeph: [0.0; 3],
            dclk: [0.0; 3],
            ura: 0,
            cbias: [0.0; MAXCODE],
            pbias: [0.0; MAXCODE],
            vcbias: [0; MAXCODE],
            vpbias: [0; MAXCODE],
            discnt: [0; MAXCODE],
            yaw_ang: 0.0,
            yaw_rate: 0.0,
            update: 0,
        }
    }
}

/// fidelity: mcssr_t — per-channel decoder control state
pub struct Mcssr {
    pub gt: Gtime,
    pub mgfid: i32,
    pub prn: i32,
    pub prn_chk_cnt: i32,
    pub buff: Vec<u8>,
    pub ibuff: usize,
    pub satlist: [i32; MAXSAT],
    pub gidlist: [i32; MAXSAT],
    pub cellmask: [i32; MAXSAT],
    pub ncell: [i32; MAXSAT],
    pub siglist: [[i32; MCSSR_MAX_SIGMASK]; MCSSR_MAX_SYS],
    pub siglist_bd3: [i32; MCSSR_MAX_SIGMASK],
    pub nsat: [i32; MCSSR_MAX_SYS],
    pub nsig: [i32; MCSSR_MAX_SYS],
    pub ns: usize,
    pub maxframe: i32,
    pub frame: i32,
    pub tow0: i32,
    pub ep0: i32,
    pub iod: i32,
    pub ftag: f64,
    pub ftag_last: f64,
    pub skip: i32,
}

impl Default for Mcssr {
    fn default() -> Self {
        Mcssr {
            gt: Gtime::default(),
            mgfid: 0,
            prn: 0,
            prn_chk_cnt: 0,
            buff: vec![0u8; MCSSR_BYTELEN],
            ibuff: 0,
            satlist: [0; MAXSAT],
            gidlist: [0; MAXSAT],
            cellmask: [0; MAXSAT],
            ncell: [0; MAXSAT],
            siglist: [[0; MCSSR_MAX_SIGMASK]; MCSSR_MAX_SYS],
            siglist_bd3: [0; MCSSR_MAX_SIGMASK],
            nsat: [0; MCSSR_MAX_SYS],
            nsig: [0; MCSSR_MAX_SYS],
            ns: 0,
            maxframe: 0,
            frame: 0,
            tow0: 0,
            ep0: 0,
            iod: 0,
            ftag: 0.0,
            ftag_last: 0.0,
            skip: 0,
        }
    }
}

/// fidelity: init_mcssr
pub fn init_mcssr(mc: &mut Mcssr, gt: Gtime) {
    mc.gt = gt;
    mc.mgfid = -1;
    mc.prn = -1;
    mc.tow0 = -1;
    mc.frame = 0;
    mc.ftag = 0.0;
    mc.ftag_last = 0.0;
    mc.skip = 0;
}

fn flgcnt16(flg: u16) -> i32 {
    let mut cnt = 0;
    for i in 0..16 {
        if (flg >> i) & 1 != 0 {
            cnt += 1;
        }
    }
    cnt
}

fn gnssid2sys(gnssid: i32) -> i32 {
    match gnssid {
        MCSSR_SYS_GPS => SYS_GPS,
        MCSSR_SYS_GLO => SYS_GLO,
        MCSSR_SYS_GAL => SYS_GAL,
        MCSSR_SYS_BDS => SYS_CMP,
        MCSSR_SYS_QZS => SYS_QZS,
        MCSSR_SYS_BD3 => SYS_CMP,
        _ => SYS_NONE,
    }
}

/// fidelity: svmask2list — MSB-first satellite enumeration with per-GNSS PRN
/// offset (QZS 193 / BD3 19)
fn svmask2list(mask: u64, gnssid: i32, satlist: &mut [i32], gidlist: &mut [i32]) -> usize {
    let mut ns = 0usize;
    let mut svbit: u64 = 1 << (MCSSR_MAX_SATMASK - 1);
    for i in 0..MCSSR_MAX_SATMASK {
        if mask & svbit != 0 {
            let offp = match gnssid {
                MCSSR_SYS_QZS => 193,
                MCSSR_SYS_BD3 => 19,
                _ => 1,
            };
            satlist[ns] = satno(gnssid2sys(gnssid), offp + i as i32);
            gidlist[ns] = gnssid;
            ns += 1;
        }
        svbit >>= 1;
    }
    ns
}

fn sigs_of(gnssid: i32) -> &'static [i32; 16] {
    match gnssid {
        MCSSR_SYS_GPS => &CSSR_SIG_GPS,
        MCSSR_SYS_GLO => &CSSR_SIG_GLO,
        MCSSR_SYS_GAL => &CSSR_SIG_GAL,
        MCSSR_SYS_BDS => &CSSR_SIG_BD2,
        MCSSR_SYS_QZS => &CSSR_SIG_QZS,
        MCSSR_SYS_BD3 => &CSSR_SIG_BD3,
        _ => &CSSR_SIG_RSV,
    }
}

/// fidelity: sigmask2list
fn sigmask2list(mask: u16, gnssid: i32, siglist: &mut [i32; MCSSR_MAX_SIGMASK]) -> usize {
    let sigs = sigs_of(gnssid);
    let mut nsig = 0usize;
    let mut sigbit: u16 = 1 << (MCSSR_MAX_SIGMASK - 1);
    for i in 0..MCSSR_MAX_SIGMASK {
        if mask & sigbit != 0 {
            if nsig < MCSSR_MAX_SIGMASK {
                siglist[nsig] = sigs[i];
            }
            nsig += 1;
        }
        sigbit >>= 1;
    }
    nsig
}

/// fidelity: mcssr_sigcode — BD2-vs-BD3 signal table selection
fn mcssr_sigcode(mc: &Mcssr, gnssid: i32, sat: i32, k: usize) -> i32 {
    if gnssid == MCSSR_SYS_BDS && sat > 0 && satsys_is_cmp_generic(sat) {
        return mc.siglist_bd3[k];
    }
    mc.siglist[gnssid as usize][k]
}

/// fidelity: adjweek — week rollover within +/-302400 s
fn adjweek(gt: &mut Gtime, tow: f64) {
    if gt.sec == 0 && gt.frac == 0.0 {
        /* upstream falls back to cpu time; the decoder is always initialized
        with a reference time in the tested lanes */
    }
    let (tow_p, week) = crate::l6time::time2gpst(*gt);
    let mut tow = tow;
    if tow < tow_p - 302400.0 {
        tow += 604800.0;
    } else if tow > tow_p + 302400.0 {
        tow -= 604800.0;
    }
    *gt = Gtime::gpst(week, tow);
}

struct Head {
    #[allow(dead_code)] // MMI decoded but unused, as upstream
    sync: i32,
    iod: i32,
    ep: i32,
    udint: f64,
}

/// fidelity: decode_mcssr_head
fn decode_mcssr_head(mc: &Mcssr, st: i32, mut i: usize) -> (usize, Head) {
    let n = if st == MCSSR_ST_MASK { 20 } else { 12 };
    let ep = getbitu(&mc.buff, i, n) as i32;
    i += n;
    let udi = getbitu(&mc.buff, i, 4) as usize;
    i += 4;
    let sync = getbitu(&mc.buff, i, 1) as i32;
    i += 1;
    let iod = getbitu(&mc.buff, i, 4) as i32;
    i += 4;
    (
        i,
        Head {
            sync,
            iod,
            ep,
            udint: SSRUDINT[udi.min(15)],
        },
    )
}

fn gnssmask_of(gnssid: i32) -> u64 {
    match gnssid {
        MCSSR_SYS_GPS => (0xFFFFFFFFu64 << 8) | 0xFF,
        MCSSR_SYS_GLO => 0xFFFFFF00u64 << 8,
        MCSSR_SYS_GAL => (0xFFFFFFFFu64 << 8) | 0xF8,
        MCSSR_SYS_BDS => (0xFFFFFFFFu64 << 8) | 0xFF,
        MCSSR_SYS_QZS => 0xFFC00000u64 << 8,
        MCSSR_SYS_BD3 => (0xFFFFFFFFu64 << 8) | 0xFF,
        _ => (0xFFFFFFFFu64 << 8) | 0xFF,
    }
}

/// fidelity: decode_mcssr_mask — ST1
fn decode_mcssr_mask(mc: &mut Mcssr, mut i: usize) -> usize {
    let (ni, head) = decode_mcssr_head(mc, MCSSR_ST_MASK, i);
    i = ni;
    mc.tow0 = head.ep / 3600 * 3600;
    mc.ep0 = head.ep % 3600;
    adjweek(&mut mc.gt, head.ep as f64);
    mc.iod = head.iod;
    mc.ns = 0;
    for j in 0..MCSSR_MAX_SYS {
        mc.nsig[j] = 0;
        mc.nsat[j] = 0;
    }
    for j in 0..MAXSAT {
        mc.cellmask[j] = 0;
    }
    let ngnss = getbitu(&mc.buff, i, 4) as i32;
    i += 4;
    for _j in 0..ngnss {
        let gnssid = getbitu(&mc.buff, i, 4) as i32;
        i += 4;
        let gnssmask = gnssmask_of(gnssid);
        let mut svmask = (getbitu(&mc.buff, i, 8) as u64) << 32;
        i += 8;
        svmask |= getbitu(&mc.buff, i, 32) as u64;
        i += 32;
        svmask &= gnssmask;
        let sigmask = getbitu(&mc.buff, i, 16) as u16;
        i += 16;
        let cmaflg = getbitu(&mc.buff, i, 1);
        i += 1;
        /* overflow guard: a repeating GNSS ID may list too many satellites */
        let mut nsat_cnt = 0usize;
        for k in 0..MCSSR_MAX_SATMASK {
            nsat_cnt += ((svmask >> k) & 1) as usize;
        }
        if mc.ns + nsat_cnt > MAXSAT {
            mc.ns = 0;
            for k in 0..MCSSR_MAX_SYS {
                mc.nsig[k] = 0;
                mc.nsat[k] = 0;
            }
            break;
        }
        let base = mc.ns;
        let mut sat_slice: Vec<i32> = vec![0; MAXSAT - base];
        let mut gid_slice: Vec<i32> = vec![0; MAXSAT - base];
        let nsat = svmask2list(svmask, gnssid, &mut sat_slice, &mut gid_slice);
        mc.satlist[base..base + nsat].copy_from_slice(&sat_slice[..nsat]);
        mc.gidlist[base..base + nsat].copy_from_slice(&gid_slice[..nsat]);
        /* rebuild siglist from scratch each time (upstream semantics: the array
        is rewritten in place; earlier systems keep their own index) */
        let mut sl = [0i32; MCSSR_MAX_SIGMASK];
        let nsig = sigmask2list(sigmask, gnssid, &mut sl);
        mc.siglist[gnssid as usize] = sl;
        if gnssid == MCSSR_SYS_BDS {
            let mut sl3 = [0i32; MCSSR_MAX_SIGMASK];
            sigmask2list(sigmask, MCSSR_SYS_BD3, &mut sl3);
            mc.siglist_bd3 = sl3;
        }
        if cmaflg != 0 {
            for k in 0..nsat {
                let cellmask = getbitu(&mc.buff, i, nsig) as u16;
                i += nsig;
                mc.cellmask[base + k] = cellmask as i32;
                mc.ncell[base + k] = flgcnt16(cellmask);
            }
        } else {
            for k in 0..nsat {
                mc.cellmask[base + k] = (1i32 << nsig) - 1;
                mc.ncell[base + k] = nsig as i32;
            }
        }
        mc.nsat[gnssid as usize] = nsat as i32;
        mc.nsig[gnssid as usize] = nsig as i32;
        mc.ns += nsat;
    }
    i
}

/// shared prologue for the correction subtypes — fidelity: tow0/iod gating
fn subtype_prologue(
    mc: &mut Mcssr,
    st: i32,
    i: usize,
    apply: &mut bool,
) -> Result<(usize, Head), ()> {
    let (ni, head) = decode_mcssr_head(mc, st, i);
    if mc.tow0 < 0 {
        *apply = false;
        return Err(());
    }
    let mut ep = head.ep;
    if mc.ep0 > ep {
        ep += 3600;
    }
    adjweek(&mut mc.gt, (mc.tow0 + ep) as f64);
    let mut h = head;
    h.ep = ep;
    if mc.iod != h.iod {
        *apply = false;
    }
    Ok((ni, h))
}

/// fidelity: decode_mcssr_oc — ST2 orbit
fn decode_mcssr_oc(mc: &mut Mcssr, ssr: &mut [Ssr], i: usize, apply: bool) -> i32 {
    let mut apply = apply;
    let (mut i, head) = match subtype_prologue(mc, MCSSR_ST_OC, i, &mut apply) {
        Ok(v) => v,
        Err(()) => return -1,
    };
    for j in 0..mc.ns {
        let n = if mc.gidlist[j] == MCSSR_SYS_GAL {
            10
        } else {
            8
        };
        let iode = getbitu(&mc.buff, i, n) as i32;
        i += n;
        let deph0 = getbits(&mc.buff, i, 15);
        i += 15;
        let deph1 = getbits(&mc.buff, i, 13);
        i += 13;
        let deph2 = getbits(&mc.buff, i, 13);
        i += 13;
        let sat = mc.satlist[j];
        if sat == 0 {
            continue;
        }
        if deph0 == MCSSR_INVALID_15BIT
            || deph1 == MCSSR_INVALID_13BIT
            || deph2 == MCSSR_INVALID_13BIT
        {
            continue;
        }
        if apply {
            let s = &mut ssr[(sat - 1) as usize];
            s.t0[0] = mc.gt;
            s.udi[0] = head.udint;
            s.iod[0] = head.iod;
            s.iode = iode;
            s.deph[0] = deph0 as f64 * 0.0016;
            s.deph[1] = deph1 as f64 * 0.0064;
            s.deph[2] = deph2 as f64 * 0.0064;
            s.ddeph = [0.0; 3];
            s.update = 1;
        }
    }
    i as i32
}

/// fidelity: decode_mcssr_cc — ST3 clock
fn decode_mcssr_cc(mc: &mut Mcssr, ssr: &mut [Ssr], i: usize, apply: bool) -> i32 {
    let mut apply = apply;
    let (mut i, head) = match subtype_prologue(mc, MCSSR_ST_CC, i, &mut apply) {
        Ok(v) => v,
        Err(()) => return -1,
    };
    for j in 0..mc.ns {
        let dclk = getbits(&mc.buff, i, 15);
        i += 15;
        let sat = mc.satlist[j];
        if sat == 0 {
            continue;
        }
        if dclk == MCSSR_INVALID_15BIT {
            continue;
        }
        if apply {
            let s = &mut ssr[(sat - 1) as usize];
            s.t0[1] = mc.gt;
            s.udi[1] = head.udint;
            s.iod[1] = head.iod;
            s.dclk[0] = dclk as f64 * 0.0016;
            s.dclk[1] = 0.0;
            s.dclk[2] = 0.0;
            s.update = 1;
        }
    }
    i as i32
}

/// fidelity: decode_mcssr_cb — ST4 code bias
fn decode_mcssr_cb(mc: &mut Mcssr, ssr: &mut [Ssr], i: usize, apply: bool) -> i32 {
    let mut apply = apply;
    let (mut i, head) = match subtype_prologue(mc, MCSSR_ST_CB, i, &mut apply) {
        Ok(v) => v,
        Err(()) => return -1,
    };
    for j in 0..mc.ns {
        let mut cbias = [0.0f64; MAXCODE];
        let mut vcbias = [0u8; MAXCODE];
        let sat = mc.satlist[j];
        let nsig = mc.nsig[mc.gidlist[j] as usize] as usize;
        let mut mask: i32 = if nsig > 0 { 1 << (nsig - 1) } else { 0 };
        for k in 0..nsig {
            let flg = mc.cellmask[j] & mask;
            mask >>= 1;
            if flg != 0 {
                let cb = getbits(&mc.buff, i, 11);
                i += 11;
                if sat == 0 {
                    continue;
                }
                let code = mcssr_sigcode(mc, mc.gidlist[j], sat, k);
                if code <= 0 {
                    continue;
                }
                cbias[(code - 1) as usize] = cb as f64 * 0.02;
                vcbias[(code - 1) as usize] = 1;
                if cb == MCSSR_INVALID_11BIT {
                    cbias[(code - 1) as usize] = SSR_INVALID_CBIAS;
                }
            }
        }
        if apply && sat > 0 {
            let s = &mut ssr[(sat - 1) as usize];
            s.t0[4] = mc.gt;
            s.udi[4] = head.udint;
            s.iod[4] = head.iod;
            for k in 0..MAXCODE {
                s.cbias[k] = cbias[k] as f32;
                s.vcbias[k] = vcbias[k];
            }
            s.update = 1;
        }
    }
    i as i32
}

/// fidelity: decode_mcssr_pb — ST5 phase bias
fn decode_mcssr_pb(mc: &mut Mcssr, ssr: &mut [Ssr], i: usize, apply: bool) -> i32 {
    let mut apply = apply;
    let (mut i, head) = match subtype_prologue(mc, MCSSR_ST_PB, i, &mut apply) {
        Ok(v) => v,
        Err(()) => return -1,
    };
    for j in 0..mc.ns {
        let mut pbias = [0.0f64; MAXCODE];
        let mut vpbias = [0u8; MAXCODE];
        let mut discnt = [0i32; MAXCODE];
        let sat = mc.satlist[j];
        let nsig = mc.nsig[mc.gidlist[j] as usize] as usize;
        let mut mask: i32 = if nsig > 0 { 1 << (nsig - 1) } else { 0 };
        for k in 0..nsig {
            let flg = mc.cellmask[j] & mask;
            mask >>= 1;
            if flg != 0 {
                let pb = getbits(&mc.buff, i, 15);
                i += 15;
                let di = getbitu(&mc.buff, i, 2) as i32;
                i += 2;
                if sat == 0 {
                    continue;
                }
                let code = mcssr_sigcode(mc, mc.gidlist[j], sat, k);
                if code <= 0 {
                    continue;
                }
                pbias[(code - 1) as usize] = pb as f64 * 0.001;
                vpbias[(code - 1) as usize] = 1;
                discnt[(code - 1) as usize] = di;
                if pb == MCSSR_INVALID_15BIT {
                    pbias[(code - 1) as usize] = SSR_INVALID_PBIAS;
                }
            }
        }
        if apply && sat > 0 {
            let s = &mut ssr[(sat - 1) as usize];
            s.t0[5] = mc.gt;
            s.udi[5] = head.udint;
            s.iod[5] = head.iod;
            s.yaw_ang = 0.0;
            s.yaw_rate = 0.0;
            for k in 0..MAXCODE {
                s.pbias[k] = pbias[k] as f32;
                s.vpbias[k] = vpbias[k];
                s.discnt[k] = discnt[k];
            }
            s.update = 1;
        }
    }
    i as i32
}

/// fidelity: decode_mcssr_ura — ST7
fn decode_mcssr_ura(mc: &mut Mcssr, ssr: &mut [Ssr], i: usize, apply: bool) -> i32 {
    let mut apply = apply;
    let (mut i, head) = match subtype_prologue(mc, MCSSR_ST_URA, i, &mut apply) {
        Ok(v) => v,
        Err(()) => return -1,
    };
    for j in 0..mc.ns {
        let ura = getbitu(&mc.buff, i, 6) as i32;
        i += 6;
        let sat = mc.satlist[j];
        if sat == 0 {
            continue;
        }
        if apply {
            let s = &mut ssr[(sat - 1) as usize];
            s.t0[3] = mc.gt;
            s.udi[3] = head.udint;
            s.iod[3] = head.iod;
            s.ura = ura;
            s.update = 1;
        }
    }
    i as i32
}

/// fidelity: decode_qzss_l6emsg — multi-frame assembly + subtype dispatch;
/// writes corrections into ssr and returns 10 on a decoded message (the caller
/// remaps to 15), 0 for incomplete/unrouted frames, -1 on protocol errors
pub fn decode_qzss_l6emsg(mc: &mut Mcssr, frame: &[u8], ssr: &mut [Ssr]) -> i32 {
    let (ok, hdr) = crate::l6route::l6_parse_header(frame);
    let preamb = hdr.preamble;
    let prn = hdr.prn as i32;
    let vid = hdr.vid;
    let mgfid = hdr.fac;
    let si = hdr.sf_ind;
    let alert = hdr.alert;
    let _ = ok;
    if preamb != crate::l6route::L6_PREAMBLE {
        return -1;
    }
    if alert != 0 {
        return -1;
    }
    if vid != 2 {
        return 0;
    }
    if mc.prn == -1 {
        mc.prn = prn;
    } else if mc.prn != prn {
        mc.prn_chk_cnt += 1;
        if mc.prn_chk_cnt < MCSSR_MAX_PRN {
            return -1;
        }
        mc.prn = prn;
    }
    mc.prn_chk_cnt = 0;
    /* frame gap: a lost frame before a continuing message discards it */
    if mc.ftag > 0.0 {
        let dt = mc.ftag - mc.ftag_last;
        if si == 0 && mc.ftag_last > 0.0 && (dt <= 0.0 || dt > 1.5) && mc.skip == 0 {
            mc.maxframe = 0;
            mc.skip = 1;
        }
        mc.ftag_last = mc.ftag;
        mc.ftag = 0.0;
    }
    if si == 1 {
        mc.maxframe = 0;
        mc.skip = 0;
    } else if mc.skip != 0 {
        return 0;
    }
    let mut i = L6_HEADER_BITS;
    if mc.maxframe <= 0 {
        let mn = getbitu(frame, i, 12);
        let st = getbitu(frame, i + 12, 4) as i32;
        if mn != RTCM_MN_CSSR {
            return -1;
        }
        mc.maxframe = FRAMELEN[st as usize];
        if mc.maxframe < 1 {
            return -1;
        }
        mc.frame = 0;
        mc.ibuff = 0;
    }
    mc.frame += 1;
    let (mut ibuff, n, mask): (usize, usize, u8) = match mc.frame {
        1 => (0, 8, 0xFE),
        2 => (211, 1, 0xFC),
        3 => (423, 2, 0xF8),
        4 => (635, 3, 0xF0),
        5 => (847, 4, 0xE0),
        _ => return -1,
    };
    mc.buff[ibuff] |= getbitu(frame, i, n) as u8;
    ibuff += 1;
    i += n;
    while i < L6_HEADER_BITS + L6DATA_BITS {
        mc.buff[ibuff] = getbitu(frame, i, 8) as u8;
        ibuff += 1;
        i += 8;
    }
    mc.buff[ibuff - 1] &= mask;
    if mc.frame != mc.maxframe {
        return 0;
    }
    let mut ret = 10;
    let mut i2 = 0usize;
    while i2 < L6DATA_BITS * mc.maxframe as usize {
        let mn = getbitu(&mc.buff, i2, 12);
        i2 += 12;
        if mn != RTCM_MN_CSSR {
            continue;
        }
        let st = getbitu(&mc.buff, i2, 4) as i32;
        i2 += 4;
        if std::env::var("MCSSR_DEBUG").is_ok() {
            eprintln!("loop i2={i2} mn={mn} st={st}");
        }
        if st != MCSSR_ST_MASK
            && st != MCSSR_ST_OC
            && st != MCSSR_ST_CC
            && st != MCSSR_ST_CB
            && st != MCSSR_ST_PB
            && st != MCSSR_ST_URA
        {
            continue;
        }
        let ni = if st == MCSSR_ST_MASK {
            if mc.mgfid != mgfid {
                mc.mgfid = mgfid;
            }
            decode_mcssr_mask(mc, i2) as i32
        } else {
            let mut apply = true;
            if (mc.mgfid & 0x1) != (mgfid & 0x1) {
                apply = false;
            }
            match st {
                MCSSR_ST_OC => decode_mcssr_oc(mc, ssr, i2, apply),
                MCSSR_ST_CC => decode_mcssr_cc(mc, ssr, i2, apply),
                MCSSR_ST_CB => decode_mcssr_cb(mc, ssr, i2, apply),
                MCSSR_ST_PB => decode_mcssr_pb(mc, ssr, i2, apply),
                MCSSR_ST_URA => decode_mcssr_ura(mc, ssr, i2, apply),
                _ => {
                    ret = -1;
                    -1
                }
            }
        };
        if ni < 0 {
            ret = -1;
            break;
        }
        if std::env::var("MCSSR_DEBUG").is_ok() {
            eprintln!("st={st} i2 {} -> {ni}", i2);
        }
        i2 = ni as usize;
    }
    mc.maxframe = 0;
    ret
}

/// fidelity: input_qzssl6e — L6 frame byte machine (1A CF FC 1D sync, 250
/// bytes) driving decode_qzss_l6emsg. the Reed-Solomon correction lane of
/// upstream lands with the RS campaign — the frame content here is
/// already-corrected bytes exactly as the corpus provides them
pub struct L6eInput {
    pub mc: Mcssr,
    pub ssr: Vec<Ssr>,
    pub nbyte: usize,
    pub frame: [u8; 250],
}

impl Default for L6eInput {
    fn default() -> Self {
        let mut mc = Mcssr::default();
        /* fidelity: init_mcssr(t0) of the upstream feed harness */
        init_mcssr(&mut mc, mrtk_core::time::Gtime::gpst(2400, 0.0));
        L6eInput {
            mc,
            ssr: vec![Ssr::default(); 256],
            nbyte: 0,
            frame: [0; 250],
        }
    }
}

pub fn input_qzssl6e(inp: &mut L6eInput, data: u8) -> i32 {
    if inp.nbyte == 0 && data != 0x1A {
        return 0;
    }
    if (inp.nbyte == 1 && data != 0xCF)
        || (inp.nbyte == 2 && data != 0xFC)
        || (inp.nbyte == 3 && data != 0x1D)
    {
        inp.nbyte = 0;
        if data != 0x1A {
            return 0;
        }
    }
    inp.frame[inp.nbyte] = data;
    inp.nbyte += 1;
    if inp.nbyte < 250 {
        return 0;
    }
    inp.nbyte = 0;
    decode_qzss_l6emsg(&mut inp.mc, &inp.frame, &mut inp.ssr)
}

/// fidelity: input_qzssl6ef — byte-pump wrapper driving input_qzssl6e from a
/// file reader; returns the first non-zero decode status, -2 at end of file,
/// or 0 every 4k bytes exactly as upstream's scan budget
pub fn input_qzssl6ef<R: std::io::Read>(inp: &mut L6eInput, reader: &mut R) -> i32 {
    /* byte-at-a-time exactly as upstream's fgetc loop: a non-zero frame status
    must not swallow the bytes after it. The reader is expected to be buffered */
    for _ in 0..4096 {
        let mut byte = [0u8; 1];
        match reader.read_exact(&mut byte) {
            Ok(()) => {}
            Err(_) => return -2,
        }
        let ret = input_qzssl6e(inp, byte[0]);
        if ret != 0 {
            return ret;
        }
    }
    0
}
