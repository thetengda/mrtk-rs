//! fidelity: mrtk_has.c — Galileo HAS (E6-B) MT1 correction decoder.
//! Reed-Solomon lane: pages arriving complete and in-order decode by direct
//! concatenation; true erasure decoding lands with the has_rs test lane.

use mrtk_core::time::Gtime;

pub const HAS_MAX_SIG: usize = 16;
pub const HAS_MAX_MID: usize = 32;
pub const HAS_MAX_IODSET: usize = 32;
pub const HAS_MAX_PAGES: usize = 32;
pub const HAS_MAX_INFLIGHT: usize = 2;
pub const HAS_PAGE_BYTES: usize = 53;
pub const MAXSAT: usize = 231;
pub const MAXCODE: usize = 70;

const HAS_DUMMY_HEADER: u32 = 0xAF3BC3;
const HAS_TIMEOUT: f64 = 150.0;
const HAS_MT1: i32 = 1;
const HAS_GNSS_GPS: i32 = 0;
const HAS_GNSS_GAL: i32 = 2;
const HAS_HASS_DONTUSE: i32 = 3;
const HAS_SATM_BITS: usize = 40;
const HAS_SIGM_BITS: usize = 16;
const HAS_DR_NA: i32 = -4096;
const HAS_DIT_NA: i32 = -2048;
const HAS_DCT_NA: i32 = -2048;
const HAS_DCC_NA: i32 = -4096;
const HAS_DCC_NU: i32 = 4095;
const HAS_CB_NA: i32 = -1024;
const HAS_PB_NA: i32 = -1024;
const HAS_MAX_LATENCY: f64 = 600.0;

pub const SYS_NONE: i32 = 0;
pub const SYS_GPS: i32 = 1;
pub const SYS_GAL: i32 = 2;

pub const CLIGHT: f64 = 299792458.0;
pub const FREQ1: f64 = 1.57542e9;
pub const FREQ2: f64 = 1.22760e9;
pub const FREQ5: f64 = 1.17645e9;
pub const FREQ6: f64 = 1.27875e9;
pub const FREQ7: f64 = 1.20714e9;
pub const FREQ8: f64 = 1.191795e9;

/* obs codes — authoritative table numbering */
pub const CODE_NONE: u8 = 0;
pub const CODE_L1C: u8 = 1;
pub const CODE_L1S: u8 = 7;
pub const CODE_L1L: u8 = 8;
pub const CODE_L1X: u8 = 12;
pub const CODE_L1B: u8 = 11;
pub const CODE_L2S: u8 = 16;
pub const CODE_L2L: u8 = 17;
pub const CODE_L2X: u8 = 18;
pub const CODE_L2W: u8 = 20;
pub const CODE_L5I: u8 = 24;
pub const CODE_L5Q: u8 = 25;
pub const CODE_L5X: u8 = 26;
pub const CODE_L7I: u8 = 27;
pub const CODE_L7Q: u8 = 28;
pub const CODE_L7X: u8 = 29;
pub const CODE_L6B: u8 = 30;
pub const CODE_L6C: u8 = 31;
pub const CODE_L6X: u8 = 33;
pub const CODE_L8I: u8 = 37;
pub const CODE_L8Q: u8 = 38;
pub const CODE_L8X: u8 = 39;

const HAS_SIG_GAL: [u8; HAS_MAX_SIG] = [
    CODE_L1B, CODE_L1C, CODE_L1X, CODE_L5I, CODE_L5Q, CODE_L5X, CODE_L7I, CODE_L7Q, CODE_L7X,
    CODE_L8I, CODE_L8Q, CODE_L8X, CODE_L6B, CODE_L6C, CODE_L6X, CODE_NONE,
];
const HAS_SIG_GPS: [u8; HAS_MAX_SIG] = [
    CODE_L1C, CODE_NONE, CODE_NONE, CODE_L1S, CODE_L1L, CODE_L1X, CODE_L2S, CODE_L2L, CODE_L2X,
    CODE_L2W, CODE_L5I, CODE_L5Q, CODE_L5X, CODE_NONE, CODE_NONE, CODE_NONE,
];

fn has_gnssid2sys(gnssid: i32) -> i32 {
    match gnssid {
        HAS_GNSS_GPS => SYS_GPS,
        HAS_GNSS_GAL => SYS_GAL,
        _ => SYS_NONE,
    }
}

fn has_sigcode(gnssid: i32, sigidx: usize) -> u8 {
    if sigidx >= HAS_MAX_SIG {
        return CODE_NONE;
    }
    match gnssid {
        HAS_GNSS_GPS => HAS_SIG_GPS[sigidx],
        HAS_GNSS_GAL => HAS_SIG_GAL[sigidx],
        _ => CODE_NONE,
    }
}

fn has_iodref_bits(gnssid: i32) -> usize {
    match gnssid {
        HAS_GNSS_GPS => 8,
        HAS_GNSS_GAL => 10,
        _ => 0,
    }
}

fn has_code2lam(sys: i32, code: u8) -> f64 {
    let freq = if sys == SYS_GAL {
        match code {
            CODE_L1B | CODE_L1C | CODE_L1X => FREQ1,
            CODE_L5I | CODE_L5Q | CODE_L5X => FREQ5,
            CODE_L7I | CODE_L7Q | CODE_L7X => FREQ7,
            CODE_L8I | CODE_L8Q | CODE_L8X => FREQ8,
            CODE_L6B | CODE_L6C | CODE_L6X => FREQ6,
            _ => 0.0,
        }
    } else if sys == SYS_GPS {
        match code {
            CODE_L1C | CODE_L1S | CODE_L1L | CODE_L1X => FREQ1,
            CODE_L2S | CODE_L2L | CODE_L2X | CODE_L2W => FREQ2,
            CODE_L5I | CODE_L5Q | CODE_L5X => FREQ5,
            _ => 0.0,
        }
    } else {
        0.0
    };
    if freq > 0.0 {
        CLIGHT / freq
    } else {
        0.0
    }
}

/* canonical band satno — fidelity: satno() */
pub fn satno_of(sys: i32, prn: i32) -> i32 {
    match sys {
        SYS_GPS if (1..=32).contains(&prn) => prn,
        SYS_GAL if (1..=36).contains(&prn) => 59 + prn,
        _ => 0,
    }
}

/// fidelity: getbitu — msb-first unsigned extraction
pub fn getbitu(buff: &[u8], pos: usize, len: usize) -> u32 {
    let mut v = 0u32;
    for i in 0..len {
        let byte = buff[(pos + i) / 8];
        let bit = (byte >> (7 - (pos + i) % 8)) & 1;
        v = (v << 1) | bit as u32;
    }
    v
}

/// fidelity: getbits — msb-first signed (two's complement)
pub fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let v = getbitu(buff, pos, len) as i64;
    let signbit = 1i64 << (len - 1);
    if v & signbit != 0 {
        (v - (1i64 << len)) as i32
    } else {
        v as i32
    }
}

fn has_bits_ok(i: usize, n: usize, nbit: usize) -> bool {
    i + n <= nbit
}

fn popcount_field(buff: &[u8], pos: usize, len: usize) -> usize {
    let mut cnt = 0;
    for i in 0..len {
        if getbitu(buff, pos + i, 1) != 0 {
            cnt += 1;
        }
    }
    cnt
}

/// fidelity: ssr_t correction record (full-width arrays)
#[derive(Clone)]
pub struct Ssr {
    pub t0: [Gtime; 6],
    pub udi: [f64; 6],
    pub iod: [i32; 6],
    pub iode: i32,
    pub iodcrc: i32,
    pub ura: i32,
    pub refd: i32,
    pub deph: [f64; 3],
    pub ddeph: [f64; 3],
    pub dclk: [f64; 3],
    pub hrclk: f64,
    pub cbias: [f32; MAXCODE],
    pub pbias: [f64; MAXCODE],
    pub stdpb: [f32; MAXCODE],
    pub vcbias: [i32; MAXCODE],
    pub vpbias: [i32; MAXCODE],
    pub discnt: [i32; MAXCODE],
    pub yaw_ang: f64,
    pub yaw_rate: f64,
    pub update: u8,
    pub vendor: i32,
}

impl Default for Ssr {
    fn default() -> Self {
        Ssr {
            t0: [Gtime::default(); 6],
            udi: [0.0; 6],
            iod: [0; 6],
            iode: 0,
            iodcrc: 0,
            ura: 0,
            refd: 0,
            deph: [0.0; 3],
            ddeph: [0.0; 3],
            dclk: [0.0; 3],
            hrclk: 0.0,
            cbias: [0.0; MAXCODE],
            pbias: [0.0; MAXCODE],
            stdpb: [0.0; MAXCODE],
            vcbias: [0; MAXCODE],
            vpbias: [0; MAXCODE],
            discnt: [0; MAXCODE],
            yaw_ang: 0.0,
            yaw_rate: 0.0,
            update: 0,
            vendor: 0,
        }
    }
}

#[derive(Clone)]
pub struct HasMask {
    pub valid: bool,
    pub nsys: usize,
    pub nsat: usize,
    pub sat: [i32; MAXSAT],
    pub gnssid: [i32; MAXSAT],
    pub code: [[u8; HAS_MAX_SIG]; MAXSAT],
    pub nsig: [usize; MAXSAT],
    pub cellmask: [u16; MAXSAT],
    pub navmsg: [i32; MAXSAT],
}

#[derive(Clone)]
pub struct HasIodset {
    pub valid: bool,
    pub iodref: [i32; MAXSAT],
}

#[derive(Clone)]
pub struct HasCollect {
    pub active: bool,
    pub mid: i32,
    pub mt: i32,
    pub ms: i32,
    pub npid: usize,
    pub t0: Gtime,
    pub pid: [u8; HAS_MAX_PAGES],
    pub page: [[u8; HAS_PAGE_BYTES]; HAS_MAX_PAGES],
}

impl Default for HasCollect {
    fn default() -> Self {
        HasCollect {
            active: false,
            mid: 0,
            mt: 0,
            ms: 0,
            npid: 0,
            t0: Gtime::default(),
            pid: [0; HAS_MAX_PAGES],
            page: [[0; HAS_PAGE_BYTES]; HAS_MAX_PAGES],
        }
    }
}

impl Default for HasMask {
    fn default() -> Self {
        HasMask {
            valid: false,
            nsys: 0,
            nsat: 0,
            sat: [0; MAXSAT],
            gnssid: [0; MAXSAT],
            code: [[0; HAS_MAX_SIG]; MAXSAT],
            nsig: [0; MAXSAT],
            cellmask: [0; MAXSAT],
            navmsg: [0; MAXSAT],
        }
    }
}

impl Default for HasIodset {
    fn default() -> Self {
        HasIodset {
            valid: false,
            iodref: [0; MAXSAT],
        }
    }
}

pub struct Has {
    pub collect: Vec<HasCollect>,
    pub mask: Vec<HasMask>,
    pub iodset: Vec<Vec<HasIodset>>,
    pub ssr: Vec<Ssr>,
}

impl Default for Has {
    fn default() -> Self {
        Has {
            collect: vec![HasCollect::default(); HAS_MAX_INFLIGHT],
            mask: vec![HasMask::default(); HAS_MAX_MID],
            iodset: vec![vec![HasIodset::default(); HAS_MAX_IODSET]; HAS_MAX_MID],
            ssr: vec![Ssr::default(); MAXSAT],
        }
    }
}

/// fidelity: has_t_mt1 — time of applicability ([1] 7.7)
fn has_t_mt1(time: Gtime, toh: i32) -> Gtime {
    let (sow_r, week) = time2gpst(time);
    let mut hr3600 = (sow_r / 3600.0).floor() * 3600.0;
    if hr3600 + toh as f64 > sow_r {
        hr3600 -= 3600.0;
    }
    Gtime::gpst(week, hr3600 + toh as f64)
}

fn time2gpst(t: Gtime) -> (f64, i32) {
    /* fidelity: time2gpst — seconds-of-week + week */
    let t0 = Gtime::gpst(0, 0.0);
    let sec = t.timediff(&t0);
    let week = (sec / 604800.0).floor() as i32;
    (sec - week as f64 * 604800.0, week)
}

fn decode_has_mask(has: &mut Has, msg: &[u8], mut i: usize, nbit: usize, mid: usize) -> i32 {
    let mut m = HasMask::default();
    if !has_bits_ok(i, 4, nbit) {
        return -1;
    }
    let nsys = getbitu(msg, i, 4) as usize;
    i += 4;
    m.nsys = nsys;
    let mut s = 0usize;
    let mut seen = [false; 16];
    for _j in 0..nsys {
        if !has_bits_ok(i, 4, nbit) {
            return -1;
        }
        let gnssid = getbitu(msg, i, 4) as i32;
        i += 4;
        let sys = has_gnssid2sys(gnssid);
        if sys == SYS_NONE {
            return -1;
        }
        if seen[gnssid as usize] {
            return -1;
        }
        seen[gnssid as usize] = true;
        if !has_bits_ok(i, HAS_SATM_BITS, nbit) {
            return -1;
        }
        let nsat = popcount_field(msg, i, HAS_SATM_BITS);
        if s + nsat > MAXSAT {
            return -1;
        }
        for k in 0..HAS_SATM_BITS {
            if getbitu(msg, i + k, 1) != 0 {
                let prn = k as i32 + 1;
                m.sat[s] = satno_of(sys, prn);
                m.gnssid[s] = gnssid;
                s += 1;
            }
        }
        i += HAS_SATM_BITS;
        if !has_bits_ok(i, HAS_SIGM_BITS + 1, nbit) {
            return -1;
        }
        let nsig = popcount_field(msg, i, HAS_SIGM_BITS);
        let cmaf = getbitu(msg, i + HAS_SIGM_BITS, 1);
        let mut codes = [0u8; HAS_MAX_SIG];
        let mut nc = 0;
        for k in 0..HAS_SIGM_BITS {
            if getbitu(msg, i + k, 1) != 0 {
                codes[nc] = has_sigcode(gnssid, k);
                nc += 1;
            }
        }
        i += HAS_SIGM_BITS;
        i += 1; /* CMAF */
        for k in (s - nsat)..s {
            m.nsig[k] = nsig;
            m.code[k][..nsig].copy_from_slice(&codes[..nsig]);
            let cell = if cmaf != 0 {
                if !has_bits_ok(i, nsig, nbit) {
                    return -1;
                }
                let v = getbitu(msg, i, nsig) as u16;
                i += nsig;
                v
            } else if nsig >= 16 {
                0xFFFF
            } else {
                ((1u32 << nsig) - 1) as u16
            };
            m.cellmask[k] = cell;
        }
        if !has_bits_ok(i, 3, nbit) {
            return -1;
        }
        let nm = getbitu(msg, i, 3) as i32;
        i += 3;
        for k in (s - nsat)..s {
            m.navmsg[k] = nm;
        }
    }
    if !has_bits_ok(i, 6, nbit) {
        return -1;
    }
    i += 6;
    m.nsat = s;
    m.valid = true;
    has.mask[mid] = m;
    i as i32
}

fn decode_has_orbit(
    has: &mut Has,
    msg: &[u8],
    mut i: usize,
    nbit: usize,
    mid: usize,
    iodset: usize,
    t0: Gtime,
) -> i32 {
    if !has_bits_ok(i, 4, nbit) {
        return -1;
    }
    i += 4;
    let mut io = HasIodset::default();
    let m = has.mask[mid].clone();
    for j in 0..m.nsat {
        let nb = has_iodref_bits(m.gnssid[j]);
        if !has_bits_ok(i, nb + 13 + 12 + 12, nbit) {
            return -1;
        }
        let iodref = getbitu(msg, i, nb) as i32;
        i += nb;
        let dr = getbits(msg, i, 13);
        i += 13;
        let dit = getbits(msg, i, 12);
        i += 12;
        let dct = getbits(msg, i, 12);
        i += 12;
        io.iodref[j] = iodref;
        let sat = m.sat[j];
        if sat == 0 {
            continue;
        }
        if dr == HAS_DR_NA || dit == HAS_DIT_NA || dct == HAS_DCT_NA {
            continue;
        }
        let s = &mut has.ssr[(sat - 1) as usize];
        /* sign convention: satpos_ssr applies rs += -R*deph, HAS x~=x+R*dR */
        s.deph[0] = -dr as f64 * 0.0025;
        s.deph[1] = -dit as f64 * 0.0080;
        s.deph[2] = -dct as f64 * 0.0080;
        s.ddeph = [0.0; 3];
        s.iode = iodref;
        s.iod[0] = iodset as i32;
        s.t0[0] = t0;
        s.udi[0] = 0.0;
        s.update = 1;
    }
    io.valid = true;
    has.iodset[mid][iodset] = io;
    i as i32
}

fn decode_has_clock(
    has: &mut Has,
    msg: &[u8],
    mut i: usize,
    nbit: usize,
    mid: usize,
    iodset: usize,
    t0: Gtime,
) -> i32 {
    if !has_bits_ok(i, 4, nbit) {
        return -1;
    }
    i += 4;
    let m = has.mask[mid].clone();
    let mut dcm = [0i32; HAS_MAX_SIG];
    for j in 0..m.nsys {
        if !has_bits_ok(i, 2, nbit) {
            return -1;
        }
        dcm[j] = getbitu(msg, i, 2) as i32;
        i += 2;
    }
    let mut prevgid = -1i32;
    let mut sysidx = -1i32;
    for j in 0..m.nsat {
        if m.gnssid[j] != prevgid {
            prevgid = m.gnssid[j];
            sysidx += 1;
        }
        let mult = dcm[sysidx as usize] + 1;
        if !has_bits_ok(i, 13, nbit) {
            return -1;
        }
        let dcc = getbits(msg, i, 13);
        i += 13;
        let sat = m.sat[j];
        if sat == 0 {
            continue;
        }
        if dcc == HAS_DCC_NA {
            continue;
        }
        let s = &mut has.ssr[(sat - 1) as usize];
        if dcc == HAS_DCC_NU {
            s.t0[1] = Gtime::default();
            continue;
        }
        s.dclk[0] = dcc as f64 * 0.0025 * mult as f64;
        s.dclk[1] = 0.0;
        s.dclk[2] = 0.0;
        s.hrclk = 0.0;
        s.iod[1] = iodset as i32;
        s.t0[1] = t0;
        s.udi[1] = 0.0;
        s.update = 1;
    }
    i as i32
}

fn decode_has_clock_subset(
    has: &mut Has,
    msg: &[u8],
    mut i: usize,
    nbit: usize,
    mid: usize,
    iodset: usize,
    t0: Gtime,
) -> i32 {
    if !has_bits_ok(i, 4 + 4, nbit) {
        return -1;
    }
    i += 4;
    let nsys_sub = getbitu(msg, i, 4) as usize;
    i += 4;
    let m = has.mask[mid].clone();
    for _g in 0..nsys_sub {
        if !has_bits_ok(i, 4 + 2, nbit) {
            return -1;
        }
        let gnssid = getbitu(msg, i, 4) as i32;
        i += 4;
        let dcm = getbitu(msg, i, 2) as i32;
        i += 2;
        let mult = dcm + 1;
        let mut base = -1i32;
        let mut nsat_gnss = 0usize;
        for j in 0..m.nsat {
            if m.gnssid[j] == gnssid {
                if base < 0 {
                    base = j as i32;
                }
                nsat_gnss += 1;
            }
        }
        if base < 0 {
            return -1;
        }
        if !has_bits_ok(i, nsat_gnss, nbit) {
            return -1;
        }
        let submask_pos = i;
        i += nsat_gnss;
        for j in 0..nsat_gnss {
            if getbitu(msg, submask_pos + j, 1) == 0 {
                continue;
            }
            if !has_bits_ok(i, 13, nbit) {
                return -1;
            }
            let dcc = getbits(msg, i, 13);
            i += 13;
            let sat = m.sat[base as usize + j];
            if sat == 0 {
                continue;
            }
            if dcc == HAS_DCC_NA {
                continue;
            }
            let s = &mut has.ssr[(sat - 1) as usize];
            if dcc == HAS_DCC_NU {
                s.t0[1] = Gtime::default();
                continue;
            }
            s.dclk[0] = dcc as f64 * 0.0025 * mult as f64;
            s.dclk[1] = 0.0;
            s.dclk[2] = 0.0;
            s.hrclk = 0.0;
            s.iod[1] = iodset as i32;
            s.t0[1] = t0;
            s.udi[1] = 0.0;
            s.update = 1;
        }
    }
    i as i32
}

fn decode_has_codebias(
    has: &mut Has,
    msg: &[u8],
    mut i: usize,
    nbit: usize,
    t0: Gtime,
    mid: usize,
) -> i32 {
    if !has_bits_ok(i, 4, nbit) {
        return -1;
    }
    i += 4;
    let m = has.mask[mid].clone();
    for j in 0..m.nsat {
        let sat = m.sat[j];
        if sat != 0 {
            let s = &mut has.ssr[(sat - 1) as usize];
            s.t0[4] = t0;
            s.udi[4] = 0.0;
            s.cbias = [0.0; MAXCODE];
            s.vcbias = [0; MAXCODE];
            s.update = 1;
        }
        for c in 0..m.nsig[j] {
            if (m.cellmask[j] >> (m.nsig[j] - 1 - c)) & 0x1 == 0 {
                continue;
            }
            if !has_bits_ok(i, 11, nbit) {
                return -1;
            }
            let cb = getbits(msg, i, 11);
            i += 11;
            if sat == 0 {
                continue;
            }
            let code = m.code[j][c];
            if code == CODE_NONE {
                continue;
            }
            let s = &mut has.ssr[(sat - 1) as usize];
            if cb == HAS_CB_NA {
                s.cbias[(code - 1) as usize] = 0.0;
                s.vcbias[(code - 1) as usize] = 0;
                s.update = 1;
                continue;
            }
            s.cbias[(code - 1) as usize] = (cb as f64 * 0.02) as f32;
            s.vcbias[(code - 1) as usize] = 1;
            s.update = 1;
        }
    }
    i as i32
}

fn decode_has_phasebias(
    has: &mut Has,
    msg: &[u8],
    mut i: usize,
    nbit: usize,
    t0: Gtime,
    mid: usize,
) -> i32 {
    if !has_bits_ok(i, 4, nbit) {
        return -1;
    }
    i += 4;
    let m = has.mask[mid].clone();
    for j in 0..m.nsat {
        let sat = m.sat[j];
        let sys = if sat != 0 {
            has_gnssid2sys(m.gnssid[j])
        } else {
            SYS_NONE
        };
        if sat != 0 {
            let s = &mut has.ssr[(sat - 1) as usize];
            s.t0[5] = t0;
            s.udi[5] = 0.0;
            s.pbias = [0.0; MAXCODE];
            s.vpbias = [0; MAXCODE];
            s.update = 1;
        }
        for c in 0..m.nsig[j] {
            if (m.cellmask[j] >> (m.nsig[j] - 1 - c)) & 0x1 == 0 {
                continue;
            }
            if !has_bits_ok(i, 11 + 2, nbit) {
                return -1;
            }
            let pb = getbits(msg, i, 11);
            i += 11;
            let pdi = getbitu(msg, i, 2) as i32;
            i += 2;
            if sat == 0 {
                continue;
            }
            let code = m.code[j][c];
            if code == CODE_NONE {
                continue;
            }
            let s = &mut has.ssr[(sat - 1) as usize];
            if pb == HAS_PB_NA {
                s.pbias[(code - 1) as usize] = 0.0;
                s.vpbias[(code - 1) as usize] = 0;
                s.update = 1;
                continue;
            }
            let lam = has_code2lam(sys, code);
            s.pbias[(code - 1) as usize] = pb as f64 * 0.01 * lam;
            s.vpbias[(code - 1) as usize] = 1;
            s.discnt[(code - 1) as usize] = pdi;
            s.update = 1;
        }
    }
    i as i32
}

/// fidelity: decode_has_mt1 — full message body with header gates
pub fn decode_has_mt1(has: &mut Has, msg: &[u8], nbit: usize, time: Gtime) -> i32 {
    if nbit < 32 {
        return -1;
    }
    let mut i = 0usize;
    let toh = getbitu(msg, i, 12) as i32;
    i += 12;
    let fmask = getbitu(msg, i, 1);
    i += 1;
    let forbit = getbitu(msg, i, 1);
    i += 1;
    let fcfull = getbitu(msg, i, 1);
    i += 1;
    let fcsub = getbitu(msg, i, 1);
    i += 1;
    let fcb = getbitu(msg, i, 1);
    i += 1;
    let fpb = getbitu(msg, i, 1);
    i += 1;
    i += 4;
    let mid = getbitu(msg, i, 5) as usize;
    i += 5;
    let iodset = getbitu(msg, i, 5) as usize;
    i += 5;
    if toh >= 3600 {
        return -1;
    }
    let (sow_r, _week) = time2gpst(time);
    let mut latency = (sow_r - toh as f64) % 3600.0;
    if latency < 0.0 {
        latency += 3600.0;
    }
    if latency > HAS_MAX_LATENCY {
        return -1;
    }
    let t0 = has_t_mt1(time, toh);
    if fmask != 0 {
        let r = decode_has_mask(has, msg, i, nbit, mid);
        if r < 0 {
            return -1;
        }
        i = r as usize;
    }
    if !has.mask[mid].valid {
        return -1;
    }
    if forbit != 0 {
        let r = decode_has_orbit(has, msg, i, nbit, mid, iodset, t0);
        if r < 0 {
            return -1;
        }
        i = r as usize;
    }
    if fcfull != 0 {
        let r = decode_has_clock(has, msg, i, nbit, mid, iodset, t0);
        if r < 0 {
            return -1;
        }
        i = r as usize;
    }
    if fcsub != 0 {
        let r = decode_has_clock_subset(has, msg, i, nbit, mid, iodset, t0);
        if r < 0 {
            return -1;
        }
        i = r as usize;
    }
    if fcb != 0 {
        let r = decode_has_codebias(has, msg, i, nbit, t0, mid);
        if r < 0 {
            return -1;
        }
        i = r as usize;
    }
    if fpb != 0 {
        let r = decode_has_phasebias(has, msg, i, nbit, t0, mid);
        if r < 0 {
            return -1;
        }
    }
    10
}

/// fidelity: has_rs_decode — true RS(255,32) erasure decoding (has_rs lane)
fn rs_decode(col: &HasCollect, out: &mut Vec<u8>) -> bool {
    let k = col.npid.min(col.ms as usize);
    let mut pages = Vec::with_capacity(k);
    let mut pids = Vec::with_capacity(k);
    for i in 0..k {
        pages.push(col.page[i]);
        pids.push(col.pid[i]);
    }
    crate::has_rs::has_rs_decode(&pages, &pids, out) == 0
        && out.len() == col.ms as usize * HAS_PAGE_BYTES
}

fn has_complete(has: &mut Has, colidx: usize, time: Gtime) -> i32 {
    let col = has.collect[colidx].clone();
    let mut out: Vec<u8> = Vec::new();
    if !rs_decode(&col, &mut out) {
        return -1;
    }
    let mut ret = 0;
    if col.mt == HAS_MT1 {
        ret = decode_has_mt1(has, &out, col.ms as usize * HAS_PAGE_BYTES * 8, time);
    }
    has.collect[colidx].active = false;
    ret
}

fn has_find_collect(has: &mut Has, mid: i32, mt: i32, time: Gtime) -> usize {
    for k in 0..HAS_MAX_INFLIGHT {
        if has.collect[k].active && has.collect[k].mid == mid && has.collect[k].mt == mt {
            if time.timediff(&has.collect[k].t0) > HAS_TIMEOUT {
                has.collect[k].active = false;
                break;
            }
            return k;
        }
    }
    let mut oldest = 0usize;
    let mut maxage = -1.0f64;
    for k in 0..HAS_MAX_INFLIGHT {
        if !has.collect[k].active {
            return k;
        }
        let age = time.timediff(&has.collect[k].t0);
        if age > maxage {
            maxage = age;
            oldest = k;
        }
    }
    oldest
}

fn has_flush(has: &mut Has) {
    for k in 0..HAS_MAX_INFLIGHT {
        has.collect[k].active = false;
    }
    for k in 0..HAS_MAX_MID {
        has.mask[k].valid = false;
    }
}

/// fidelity: has_input_page — page collection + completion decode
pub fn has_input_page(has: &mut Has, _prn: i32, page56: &[u8], time: Gtime) -> i32 {
    let header = getbitu(page56, 0, 24);
    if header == HAS_DUMMY_HEADER {
        return 0;
    }
    let hass = getbitu(page56, 0, 2) as i32;
    let mt = getbitu(page56, 4, 2) as i32;
    let mid = getbitu(page56, 6, 5) as i32;
    let ms = getbitu(page56, 11, 5) as i32 + 1;
    let pid = getbitu(page56, 16, 8) as i32;
    if hass == HAS_HASS_DONTUSE {
        has_flush(has);
        return 0;
    }
    if pid == 0 || mt != HAS_MT1 {
        return 0;
    }
    let ci = has_find_collect(has, mid, mt, time);
    {
        let col = &mut has.collect[ci];
        if !col.active || col.mid != mid || col.mt != mt || col.ms != ms {
            *col = HasCollect::default();
            col.active = true;
            col.mid = mid;
            col.mt = mt;
            col.ms = ms;
            col.t0 = time;
        }
        for k in 0..col.npid {
            if col.pid[k] == pid as u8 {
                return 0;
            }
        }
        if col.npid >= HAS_MAX_PAGES {
            return 0;
        }
        col.pid[col.npid] = pid as u8;
        col.page[col.npid].copy_from_slice(&page56[3..3 + HAS_PAGE_BYTES]);
        col.npid += 1;
        if col.npid < col.ms as usize {
            return 0;
        }
    }
    has_complete(has, ci, time)
}

/// fidelity: has_input_msg — direct recovered-message decode
pub fn has_input_msg(has: &mut Has, _prn: i32, msg: &[u8], time: Gtime) -> i32 {
    if msg.is_empty() {
        return 0;
    }
    decode_has_mt1(has, msg, msg.len() * 8, time)
}

/// fidelity: has_sel_biascode — bias reference signal per observation code
pub fn has_sel_biascode(sys: i32, code: u8) -> u8 {
    if sys == SYS_GAL {
        match code {
            CODE_L1B | CODE_L1C | CODE_L1X => CODE_L1X,
            CODE_L5I | CODE_L5Q | CODE_L5X => CODE_L5X,
            CODE_L7I | CODE_L7Q | CODE_L7X => CODE_L7X,
            CODE_L8I | CODE_L8Q | CODE_L8X => CODE_L8X,
            CODE_L6B | CODE_L6C | CODE_L6X => CODE_L6X,
            _ => CODE_NONE,
        }
    } else if sys == SYS_GPS {
        match code {
            CODE_L1C => CODE_L1C,
            CODE_L1S | CODE_L1L | CODE_L1X => CODE_L1X,
            CODE_L2S | CODE_L2L | CODE_L2X => CODE_L2X,
            CODE_L2W => CODE_L2W,
            CODE_L5I | CODE_L5Q | CODE_L5X => CODE_L5X,
            _ => CODE_NONE,
        }
    } else {
        CODE_NONE
    }
}

/// fidelity: has_sel_bias — pick the valid bias signal for an obs code
pub fn has_sel_bias(ssr: &Ssr, sys: i32, code: u8, phase: bool) -> u8 {
    let valid: &[i32; MAXCODE] = if phase { &ssr.vpbias } else { &ssr.vcbias };
    let sig = has_sel_biascode(sys, code);
    if sig == CODE_NONE {
        return CODE_NONE;
    }
    if valid[(code - 1) as usize] != 0 {
        return code;
    }
    if valid[(sig - 1) as usize] != 0 {
        return sig;
    }
    for c in 1..=MAXCODE as u8 {
        if valid[(c - 1) as usize] != 0 && has_sel_biascode(sys, c) == sig {
            return c;
        }
    }
    sig
}
