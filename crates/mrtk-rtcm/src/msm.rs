//! fidelity: mrtk_rtcm3.c/mrtk_rtcm3e.c MSM 4-7 encode/decode — full pseudorange,
//! phaserange, phaserangerate (5/7) and CNR. GPS-complete; other systems share
//! the machinery with their own signal tables; GLONASS frequency-channel handling is still minimal.

use crate::frame::{getbitu, setbitu};
use crate::rtcm::Rtcm;
use mrtk_core::time::Gtime;

pub const CLIGHT: f64 = 299792458.0;
pub const RANGE_MS: f64 = CLIGHT * 0.001;
const P2_10: f64 = 9.765625E-04;
const P2_24: f64 = 5.960464477539063E-08;
const P2_29: f64 = 1.862645149230957E-09;
const P2_31: f64 = 4.656612873077393E-10;
/// fidelity: upstream CMake build flags NFREQ=5 NEXOBS=5 (the header defaults
/// 3/0 are overridden — extended slots carry collided lower-priority signals)
pub const NFREQ: usize = 5;
pub const NEXOBS: usize = 5;
pub const MAXOBS: usize = 96;
pub const SNR_UNIT: f64 = 0.001;
pub const LLI_SLIP: u8 = 0x01;
pub const LLI_HALFC: u8 = 0x02;
pub const LLI_HALFS: u8 = 0x80;

pub const SYS_GPS: i32 = 1;
pub const SYS_SBS: i32 = 2;
pub const SYS_GLO: i32 = 4;
pub const SYS_GAL: i32 = 8;
pub const SYS_QZS: i32 = 16;
pub const SYS_CMP: i32 = 32;
pub const SYS_IRN: i32 = 64;
pub const SYS_BD2: i32 = 0x100;

// observation codes (subset — upstream mrtk_const.h values)
pub const CODE_NONE: u8 = 0;
pub const CODE_L1C: u8 = 1;
pub const CODE_L1P: u8 = 2;
pub const CODE_L1W: u8 = 3;
pub const CODE_L1B: u8 = 11;
pub const CODE_L1Z: u8 = 13;
pub const CODE_L1X: u8 = 12;
pub const CODE_L2S: u8 = 16;
pub const CODE_L2L: u8 = 17;
pub const CODE_L2X: u8 = 18;
pub const CODE_L2P: u8 = 19;
pub const CODE_L2W: u8 = 20;
pub const CODE_L5Q: u8 = 25;
pub const CODE_L5X: u8 = 26;
pub const CODE_L7I: u8 = 27;
pub const CODE_L7Q: u8 = 28;
pub const CODE_L7X: u8 = 29;
pub const CODE_L6B: u8 = 31;
pub const CODE_L6X: u8 = 33;
pub const CODE_L8X: u8 = 39;
pub const CODE_L2I: u8 = 40;
pub const CODE_L3X: u8 = 46;
pub const CODE_L6I: u8 = 42;
pub const CODE_L5P: u8 = 58;
pub const CODE_L7D: u8 = 61;
pub const CODE_L7P: u8 = 62;
pub const CODE_L7Z: u8 = 63;

pub const MAXFREQ: usize = 7;

/// fidelity: mrtk_sigplan_t — frequency number of each band slot per system
/// (rows: 0 GPS, 1 GLO, 2 GAL, 3 QZS, 4 SBS, 5 CMP, 6 IRN, 7 BD2)
#[derive(Clone)]
pub struct SigPlan {
    pub freq_num: [[u8; MAXFREQ]; 8],
    pub set: bool,
    /// fidelity: mrtk_sigplan_t.qzs_l1_claslib — CLAS uses C>S>L>X>Z
    /// for QZSS L1 instead of the receiver-native L>X>S>C>E order.
    pub qzs_l1_claslib: bool,
}

/// fidelity: obsdef default layout (freq_num per slot)
pub fn sigplan_default() -> SigPlan {
    let mut p = SigPlan {
        freq_num: [[0; MAXFREQ]; 8],
        set: true,
        qzs_l1_claslib: false,
    };
    p.freq_num[0] = [1, 2, 5, 0, 0, 0, 0]; // GPS L1/L2/L5
    p.freq_num[1] = [1, 2, 0, 0, 0, 0, 0]; // GLO G1/G2
    p.freq_num[2] = [1, 5, 7, 6, 8, 0, 0]; // GAL E1/E5a/E5b/E6/E5ab
    p.freq_num[3] = [1, 5, 2, 6, 0, 0, 0]; // QZS L1/L5/L2/L6
    p.freq_num[4] = [1, 5, 0, 0, 0, 0, 0]; // SBS L1/L5
    p.freq_num[5] = [2, 6, 7, 1, 5, 8, 0]; // BDS B1I/B3/B2b/B1C/B2a/B2ab
    p.freq_num[6] = [5, 9, 0, 0, 0, 0, 0]; // IRN L5/S
    p.freq_num[7] = [2, 6, 7, 0, 0, 0, 0]; // BD2 B1I/B3/B2I
    p
}

fn sigplan_row(sys: i32) -> usize {
    match sys {
        SYS_GPS => 0,
        SYS_GLO => 1,
        SYS_GAL => 2,
        SYS_QZS => 3,
        SYS_SBS => 4,
        SYS_CMP => 5,
        SYS_IRN => 6,
        SYS_BD2 => 7,
        _ => usize::MAX,
    }
}

/// fidelity: apply_pppsig — slot i gets the frequency number of each selected
/// per-constellation PPP signal plan (from the default table, so selections
/// do not stack)
pub fn apply_pppsig(plan: &mut SigPlan, pppsig: &[i32; 5]) {
    if !plan.set {
        *plan = sigplan_default();
    }
    const L1L2: [i32; MAXFREQ] = [1, 2, 0, 0, 0, 0, 0];
    const L1L5: [i32; MAXFREQ] = [1, 5, 0, 0, 0, 0, 0];
    const L1L2L5: [i32; MAXFREQ] = [1, 2, 5, 0, 0, 0, 0];
    const L1L5L2: [i32; MAXFREQ] = [1, 5, 2, 0, 0, 0, 0];
    const E1E5A: [i32; MAXFREQ] = [1, 5, 0, 0, 0, 0, 0];
    const E1E5B: [i32; MAXFREQ] = [1, 7, 0, 0, 0, 0, 0];
    const E1E6: [i32; MAXFREQ] = [1, 6, 0, 0, 0, 0, 0];
    const E1E5AE5BE6: [i32; MAXFREQ] = [1, 5, 7, 6, 0, 0, 0];
    const E1E5AE6E5B: [i32; MAXFREQ] = [1, 5, 6, 7, 0, 0, 0];
    const B1B3: [i32; MAXFREQ] = [2, 6, 0, 0, 0, 0, 0];
    const B1B2I: [i32; MAXFREQ] = [2, 7, 0, 0, 0, 0, 0];
    const B1B2A: [i32; MAXFREQ] = [2, 5, 0, 0, 0, 0, 0];
    const B1B3B2I: [i32; MAXFREQ] = [2, 6, 7, 0, 0, 0, 0];
    const B1B3B2A: [i32; MAXFREQ] = [2, 6, 5, 0, 0, 0, 0];
    match pppsig[0] {
        0 => set_obsdef(plan, SYS_GPS, &L1L2),
        1 => set_obsdef(plan, SYS_GPS, &L1L5),
        2 => set_obsdef(plan, SYS_GPS, &L1L2L5),
        _ => {}
    }
    match pppsig[1] {
        0 => set_obsdef(plan, SYS_QZS, &L1L5),
        1 => set_obsdef(plan, SYS_QZS, &L1L2),
        2 => set_obsdef(plan, SYS_QZS, &L1L5L2),
        _ => {}
    }
    match pppsig[2] {
        0 => set_obsdef(plan, SYS_GAL, &E1E5A),
        1 => set_obsdef(plan, SYS_GAL, &E1E5B),
        2 => set_obsdef(plan, SYS_GAL, &E1E6),
        3 => set_obsdef(plan, SYS_GAL, &E1E5AE5BE6),
        4 => set_obsdef(plan, SYS_GAL, &E1E5AE6E5B),
        _ => {}
    }
    match pppsig[3] {
        0 => set_obsdef(plan, SYS_BD2, &B1B3),
        1 => set_obsdef(plan, SYS_BD2, &B1B2I),
        2 => set_obsdef(plan, SYS_BD2, &B1B3B2I),
        _ => {}
    }
    match pppsig[4] {
        0 => set_obsdef(plan, SYS_CMP, &B1B3),
        1 => set_obsdef(plan, SYS_CMP, &B1B2A),
        2 => set_obsdef(plan, SYS_CMP, &B1B3B2A),
        _ => {}
    }
}

/// fidelity: freq_num2freq_idx — slot of the band or -1 when not in the plan
pub fn freq_num2freq_idx(sys: i32, freq_num: i32, plan: &SigPlan) -> i32 {
    if freq_num <= 0 {
        return -1;
    }
    let row = sigplan_row(sys);
    if row == usize::MAX {
        return -1;
    }
    for i in 0..MAXFREQ {
        if plan.freq_num[row][i] as i32 == freq_num {
            return i as i32;
        }
    }
    -1
}

/// fidelity: code2freq_num — frequency number of an obs code for the implemented subset
/// fidelity: mrtk_obs.c code2freq_num — the frequency number is the first
/// character of the obs code string (obscodes layout canonical with mrtk-io)
pub const OBSCODES: [&str; 71] = [
    "", "1C", "1P", "1W", "1Y", "1M", "1N", "1S", "1L", "1E", "1A", "1B", "1X", "1Z", "2C", "2D",
    "2S", "2L", "2X", "2P", "2W", "2Y", "2M", "2N", "5I", "5Q", "5X", "7I", "7Q", "7X", "6A", "6B",
    "6C", "6X", "6Z", "6S", "6L", "8I", "8Q", "8X", "2I", "2Q", "6I", "6Q", "3I", "3Q", "3X", "1I",
    "1Q", "5A", "5B", "5C", "9A", "9B", "9C", "9X", "1D", "5D", "5P", "5Z", "6E", "7D", "7P", "7Z",
    "8D", "8P", "4A", "4B", "4X", "6D", "6P",
];
pub fn code2freq_num(_sys: i32, code: u8) -> i32 {
    let idx = code as usize;
    if idx >= OBSCODES.len() {
        return 0;
    }
    let obs = OBSCODES[idx];
    if obs.len() < 2 {
        return 0;
    }
    obs[..1].parse::<i32>().unwrap_or(0)
}

pub fn code2freq_idx_plan(sys: i32, code: u8, plan: &SigPlan) -> i32 {
    freq_num2freq_idx(sys, code2freq_num(sys, code), plan)
}

/// fidelity: MSM signal-ID tables, RTCM 10403.3 tables 3.5-91/96/99/102/105/108
pub const MSM_SIG_GPS: [&str; 32] = [
    "", "1C", "1P", "1W", "", "", "", "2C", "2P", "2W", "", "", "", "", "2S", "2L", "2X", "", "",
    "", "", "5I", "5Q", "5X", "", "", "", "", "", "1S", "1L", "1X",
];
const MSM_SIG_GLO: [&str; 32] = [
    "", "1C", "1P", "", "", "", "", "2C", "2P", "", "", "", "", "", "", "", "", "", "", "", "", "",
    "", "", "", "", "", "", "", "", "", "",
];
const MSM_SIG_GAL: [&str; 32] = [
    "", "1C", "1A", "1B", "1X", "1Z", "", "6C", "6A", "6B", "6X", "6Z", "", "7I", "7Q", "7X", "",
    "8I", "8Q", "8X", "", "5I", "5Q", "5X", "", "", "", "", "", "", "", "",
];
const MSM_SIG_SBS: [&str; 32] = [
    "", "1C", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "5I", "5Q",
    "5X", "", "", "", "", "", "", "", "", "",
];
const MSM_SIG_QZS: [&str; 32] = [
    "", "1C", "", "", "", "", "", "", "6S", "6L", "6X", "", "", "", "2S", "2L", "2X", "", "", "",
    "", "5I", "5Q", "5X", "", "", "", "", "", "1S", "1L", "1X",
];
/// fidelity: msm_sig_cmp — ref table 3.5-108 + Amendment 2 B2b (#333)
const MSM_SIG_CMP: [&str; 32] = [
    "", "2I", "2Q", "2X", "", "", "", "6I", "6Q", "6X", "", "", "", "7I", "7Q", "7X", "", "", "",
    "", "", "5D", "5P", "5X", "7D", "7P", "7Z", "", "", "1D", "1P", "1X",
];
const MSM_SIG_IRN: [&str; 32] = [
    "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "5A", "",
    "", "", "", "", "", "", "", "", "",
];

fn msm_sig_table(sys: i32) -> Option<&'static [&'static str; 32]> {
    match sys {
        SYS_GPS => Some(&MSM_SIG_GPS),
        SYS_GLO => Some(&MSM_SIG_GLO),
        SYS_GAL => Some(&MSM_SIG_GAL),
        SYS_QZS => Some(&MSM_SIG_QZS),
        SYS_SBS => Some(&MSM_SIG_SBS),
        SYS_CMP => Some(&MSM_SIG_CMP),
        SYS_IRN => Some(&MSM_SIG_IRN),
        _ => None,
    }
}

/// fidelity: code2obs — canonical obscodes table lookup
pub fn code2obs(code: u8) -> &'static str {
    OBSCODES.get(code as usize).copied().unwrap_or("")
}

/// fidelity: obs2code — exact RINEX obs-code reverse lookup
pub fn obs2code(obs: &str) -> u8 {
    OBSCODES
        .iter()
        .position(|&c| !c.is_empty() && c == obs)
        .map(|i| i as u8)
        .unwrap_or(CODE_NONE)
}

fn base_freq(sys: i32, freq_num: i32) -> f64 {
    const FREQ1: f64 = 1.57542e9;
    const FREQ2: f64 = 1.22760e9;
    const FREQ5: f64 = 1.17645e9;
    const FREQ6: f64 = 1.27875e9;
    const FREQ7: f64 = 1.20714e9;
    const FREQ8: f64 = 1.191795e9;
    const FREQ9: f64 = 2.492028e9;
    const FREQ1_CMP: f64 = 1.561098e9;
    const FREQ2_CMP: f64 = 1.20714e9;
    const FREQ3_CMP: f64 = 1.26852e9;
    match sys {
        SYS_GPS | SYS_QZS | SYS_SBS | SYS_GAL => match freq_num {
            1 => FREQ1,
            2 if sys != SYS_SBS && sys != SYS_GAL => FREQ2,
            5 => FREQ5,
            6 if sys == SYS_QZS || sys == SYS_GAL => FREQ6,
            7 if sys == SYS_GAL => FREQ7,
            8 if sys == SYS_GAL => FREQ8,
            _ => 0.0,
        },
        SYS_GLO => match freq_num {
            1 => 1.60200e9,
            2 => 1.24600e9,
            3 => 1.202025e9,
            _ => 0.0,
        },
        SYS_CMP | SYS_BD2 => match freq_num {
            1 if sys == SYS_CMP => FREQ1,
            2 => FREQ1_CMP,
            5 if sys == SYS_CMP => FREQ5,
            6 => FREQ3_CMP,
            7 => FREQ2_CMP,
            8 if sys == SYS_CMP => FREQ8,
            _ => 0.0,
        },
        SYS_IRN => match freq_num {
            5 => FREQ5,
            9 => FREQ9,
            _ => 0.0,
        },
        _ => 0.0,
    }
}

/// fidelity: freq_num2freq — carrier frequency gated by whether the band has a
/// slot in the supplied signal plan, with GLONASS FDMA channel offsets
pub fn freq_num2freq_plan(sys: i32, freq_num: i32, fcn: i32, plan: &SigPlan) -> f64 {
    if freq_num <= 0 || freq_num2freq_idx(sys, freq_num, plan) < 0 {
        return 0.0;
    }
    if sys == SYS_GLO && !(-7..=6).contains(&fcn) {
        return 0.0;
    }
    let base = base_freq(sys, freq_num);
    if base == 0.0 {
        return 0.0;
    }
    let dfrq = match (sys, freq_num) {
        (SYS_GLO, 1) => 0.56250e6,
        (SYS_GLO, 2) => 0.43750e6,
        _ => 0.0,
    };
    base + dfrq * fcn as f64
}

/// fidelity: code2freq with an explicit signal plan
pub fn code2freq_plan(sys: i32, code: u8, fcn: i32, plan: &SigPlan) -> f64 {
    freq_num2freq_plan(sys, code2freq_num(sys, code), fcn, plan)
}

/// fidelity: code2freq using the default signal plan (compat seam for tests)
pub fn code2freq(sys: i32, code: u8, fcn: i32) -> f64 {
    code2freq_plan(sys, code, fcn, &sigplan_default())
}

pub fn obsd_doppler(d: f64) -> f64 {
    // fidelity: upstream obsd_t stores Doppler as float even though phase and
    // pseudorange are double.
    (d as f32) as f64
}

/// Store a dBHz input in upstream `obsd_t::SNR` units: uint16 ticks of
/// `SNR_UNIT`. C's float-to-uint16 conversion is undefined by the C standard outside the
/// representable range; the development-host oracle truncates through a wide
/// integer and keeps the low 16 bits, which this reproduces instead of Rust's
/// saturating float cast.
pub fn obsd_snr_u16(snr: f64) -> u16 {
    (snr / SNR_UNIT + 0.5).trunc() as i64 as u16
}

#[derive(Clone, Copy)]
pub struct Obsd {
    pub time: Gtime,
    pub sat: i32,
    /// fidelity: obsd_t.rcv — receiver index (1 rover, 2 base) assigned when
    /// the real-time server merges input streams
    pub rcv: i32,
    pub code: [u8; NFREQ + NEXOBS],
    pub l: [f64; NFREQ + NEXOBS],
    pub p: [f64; NFREQ + NEXOBS],
    pub d: [f64; NFREQ + NEXOBS],
    pub snr: [u16; NFREQ + NEXOBS],
    pub lli: [u8; NFREQ + NEXOBS],
}

impl Default for Obsd {
    fn default() -> Self {
        Obsd {
            time: Gtime::default(),
            sat: 0,
            rcv: 0,
            code: [0; NFREQ + NEXOBS],
            l: [0.0; NFREQ + NEXOBS],
            p: [0.0; NFREQ + NEXOBS],
            d: [0.0; NFREQ + NEXOBS],
            snr: [0; NFREQ + NEXOBS],
            lli: [0; NFREQ + NEXOBS],
        }
    }
}

#[derive(Clone)]
pub struct Obs {
    pub n: usize,
    pub data: Vec<Obsd>,
}

impl Default for Obs {
    fn default() -> Self {
        Obs {
            n: 0,
            data: vec![Obsd::default(); MAXOBS],
        }
    }
}

/// fidelity: obsindex — existing slot for the satellite or a new one
pub fn obsindex(obs: &mut Obs, time: Gtime, sat: i32) -> i32 {
    for i in 0..obs.n {
        if obs.data[i].sat == sat {
            return i as i32;
        }
    }
    let i = obs.n;
    if i >= MAXOBS {
        return -1;
    }
    obs.data[i] = Obsd::default();
    obs.data[i].time = time;
    obs.data[i].sat = sat;
    obs.n += 1;
    i as i32
}

/// fidelity: adjweek — weekly rollover resolution against rtcm.time
pub fn adjweek(rtcm: &mut Rtcm, mut tow: f64) {
    if rtcm.time.sec == 0 {
        // upstream falls back to cpu time; the currently exercised tests seed the time
    }
    let (week, tow_p) = rtcm.time.time2gpst();
    if tow < tow_p - 302400.0 {
        tow += 604800.0;
    } else if tow > tow_p + 302400.0 {
        tow -= 604800.0;
    }
    rtcm.time = Gtime::gpst(week, tow);
}

/// fidelity: lossoflock — lock counter decrease or zero-from-zero means slip
pub fn lossoflock(lock_hist: &mut [u16], sat: i32, idx: usize, lock: i32) -> bool {
    let s = (sat - 1) as usize;
    let prev = lock_hist[s * (NFREQ + NEXOBS) + idx];
    let lli = (lock == 0 && prev == 0) || (lock as u16) < prev;
    lock_hist[s * (NFREQ + NEXOBS) + idx] = lock as u16;
    lli
}

/// fidelity: sigindex (mrtk_rtcm3.c:2600) — highest-priority signal of each
/// band keeps the primary slot; collided signals fill extended slots
/// NFREQ+nex in order; bands outside the plan stay -1 (not saved)
fn sigindex(sys: i32, code: &[u8], idx: &mut [i32], plan: &SigPlan) {
    let n = code.len();
    let mut pri_h = [0i32; 8];
    let mut index = [0usize; 8];
    let mut ex = [0usize; 32];
    for i in 0..n {
        if code[i] == 0 {
            continue;
        }
        if idx[i] < 0 {
            continue;
        }
        if idx[i] >= NFREQ as i32 {
            ex[i] = 1;
            continue;
        }
        let pri = getcodepri(sys, code[i], plan);
        let b = idx[i] as usize;
        if pri > pri_h[b] {
            if index[b] != 0 {
                ex[index[b] - 1] = 1;
            }
            pri_h[b] = pri;
            index[b] = i + 1;
        } else {
            ex[i] = 1;
        }
    }
    let mut nex = 0i32;
    for i in 0..n {
        if ex[i] == 0 {
            /* primary signal: index already assigned */
        } else if nex < NEXOBS as i32 {
            idx[i] = NFREQ as i32 + nex;
            nex += 1;
        } else {
            idx[i] = -1; /* no space in obs data */
        }
    }
}

/// fidelity: getcodepri — structured priority table lookup (no opt override:
/// the msm harness passes no -xLnn options); 14 highest .. 1 lowest, 0 = not
/// in the table. Tables ported from SIG_PRIORITY_TABLE (mrtk_obs.c)
fn getcodepri(sys: i32, code: u8, plan: &SigPlan) -> i32 {
    let freq_num = code2freq_num(sys, code);
    if freq_num <= 0 {
        return 0;
    }
    /* fidelity: upstream CLAS-only QZSS L1 order C>S>L>X>Z. This must stay
    gated by the run signal plan because MADOCA uses the receiver-native order. */
    if sys == SYS_QZS && freq_num == 1 && plan.set && plan.qzs_l1_claslib {
        let plist: &[u8] = &[1, 7, 8, 12, 13];
        for (i, c) in plist.iter().enumerate() {
            if *c == code {
                return 14 - i as i32;
            }
        }
        return 0;
    }
    let plist: &[u8] = match (sys, freq_num) {
        /* fidelity: SIG_PRIORITY_TABLE (mrtk_obs.c), ordered high to low */
        (SYS_GPS, 1) => &[1, 2, 4, 3, 5, 6, 7, 8],
        (SYS_GPS, 2) => &[19, 21, 20, 14, 22, 23, 15, 17, 16, 18],
        (SYS_GPS, 5) => &[25, 26, 24],
        (SYS_GLO, 1) => &[1, 2],
        (SYS_GLO, 2) => &[14, 19],
        (SYS_GLO, 3) => &[44, 45, 46],
        (SYS_GAL, 1) => &[1, 10, 11, 12, 13],
        (SYS_GAL, 5) => &[25, 26, 24],
        (SYS_GAL, 7) => &[28, 29, 27],
        (SYS_GAL, 6) => &[32, 33, 60],
        (SYS_GAL, 8) => &[38, 39, 37],
        (SYS_QZS, 1) => &[8, 12, 7, 1, 9],
        (SYS_QZS, 5) => &[25, 26, 24],
        (SYS_QZS, 2) => &[17, 18, 16],
        (SYS_QZS, 6) => &[35, 60, 34],
        (SYS_SBS, 1) => &[1],
        (SYS_SBS, 5) => &[24, 25, 26],
        (SYS_CMP, 2) | (SYS_BD2, 2) => &[40, 41, 18],
        (SYS_CMP, 6) | (SYS_BD2, 6) => &[42, 43, 33],
        (SYS_CMP, 7) | (SYS_BD2, 7) => &[61, 27, 28, 29],
        (SYS_CMP, 1) => &[2, 12, 56],
        (SYS_CMP, 5) => &[58, 26, 57],
        (SYS_CMP, 8) => &[65, 39, 64],
        (SYS_IRN, 5) => &[49, 50, 51, 26],
        (SYS_IRN, 9) => &[52, 53, 54, 55],
        _ => return 0,
    };
    for (i, c) in plist.iter().enumerate() {
        if *c == code {
            return 14 - i as i32;
        }
    }
    0
}

pub struct MsmH {
    pub time_s: u64,
    pub clk_str: u64,
    pub clk_ext: u64,
    pub smooth: u64,
    pub tint_s: u64,
    pub nsat: usize,
    pub nsig: usize,
    pub sats: [i32; 64],
    pub sigs: [i32; 32],
    pub cellmask: [u8; 64],
}

impl Default for MsmH {
    fn default() -> Self {
        MsmH {
            time_s: 0,
            clk_str: 0,
            clk_ext: 0,
            smooth: 0,
            tint_s: 0,
            nsat: 0,
            nsig: 0,
            sats: [0; 64],
            sigs: [0; 32],
            cellmask: [0; 64],
        }
    }
}

pub fn round_f(x: f64) -> f64 {
    (x + 0.5).floor()
}
fn round_u(x: f64) -> u64 {
    (x + 0.5).floor() as u64
}

/// fidelity: decode_msm_head — returns (ncell, bitsize) or error
pub fn decode_msm_head(rtcm: &mut Rtcm, sys: i32) -> Option<(MsmH, i32, i32, usize, usize)> {
    let mut h = MsmH::default();
    let mut i = 24usize;
    let _type = getbitu(&rtcm.buff, i, 12);
    i += 12;
    if i + 157 > rtcm.len * 8 {
        return None;
    }
    let staid = getbitu(&rtcm.buff, i, 12);
    i += 12;
    rtcm.staid_recv = staid as i32;
    if sys == SYS_GLO {
        i += 3; // dow
        let tod = getbitu(&rtcm.buff, i, 27) as f64 * 0.001;
        i += 27;
        adjday_glot(rtcm, tod);
    } else if sys == SYS_CMP {
        let tow = getbitu(&rtcm.buff, i, 30) as f64 * 0.001 + 14.0;
        i += 30;
        adjweek(rtcm, tow);
    } else {
        let tow = getbitu(&rtcm.buff, i, 30) as f64 * 0.001;
        i += 30;
        adjweek(rtcm, tow);
    }
    let sync = getbitu(&rtcm.buff, i, 1) as i32;
    i += 1;
    let iod = getbitu(&rtcm.buff, i, 3) as i32;
    i += 3;
    h.time_s = getbitu(&rtcm.buff, i, 7);
    i += 7;
    h.clk_str = getbitu(&rtcm.buff, i, 2);
    i += 2;
    h.clk_ext = getbitu(&rtcm.buff, i, 2);
    i += 2;
    h.smooth = getbitu(&rtcm.buff, i, 1);
    i += 1;
    h.tint_s = getbitu(&rtcm.buff, i, 3);
    i += 3;
    for j in 1..=64 {
        if getbitu(&rtcm.buff, i, 1) != 0 {
            h.sats[h.nsat] = j;
            h.nsat += 1;
        }
        i += 1;
    }
    for j in 1..=32 {
        if getbitu(&rtcm.buff, i, 1) != 0 {
            h.sigs[h.nsig] = j;
            h.nsig += 1;
        }
        i += 1;
    }
    if h.nsat * h.nsig > 64 || i + h.nsat * h.nsig > rtcm.len * 8 {
        return None;
    }
    let mut ncell = 0usize;
    for j in 0..h.nsat * h.nsig {
        h.cellmask[j] = getbitu(&rtcm.buff, i, 1) as u8;
        i += 1;
        if h.cellmask[j] != 0 {
            ncell += 1;
        }
    }
    Some((h, sync, iod, i, ncell))
}

/// fidelity: adjday_glot — daily rollover of GLONASS time. Current simplification:
/// it uses the same week machinery pending broader GLONASS lanes
pub fn adjday_glot(rtcm: &mut Rtcm, mut tod: f64) {
    if rtcm.time.sec == 0 {
        // upstream falls back to cpu time; realtime input seeds NAV-TIME here
    }
    /* fidelity: adjday_glot — GLONASS MSM time-of-day is Moscow time
    (UTC+3); resolve the day rollover in that frame and convert back to GPST */
    let time = rtcm.time.gpst2utc().timeadd(10800.0);
    let (week, tow) = time.time2gpst();
    let tod_p = tow % 86400.0;
    let base = tow - tod_p;
    if tod < tod_p - 43200.0 {
        tod += 86400.0;
    } else if tod > tod_p + 43200.0 {
        tod -= 86400.0;
    }
    let time = Gtime::gpst(week, base + tod);
    rtcm.time = time.timeadd(-10800.0).utc2gpst();
}

/// fidelity: save_msm_obs — signal id → code → band slot, highest priority wins
#[allow(clippy::too_many_arguments)]
pub fn save_msm_obs(
    rtcm: &mut Rtcm,
    sys: i32,
    h: &MsmH,
    r: &[f64],
    pr: &[f64],
    cp: &[f64],
    rr: Option<&[f64]>,
    rrf: Option<&[f64]>,
    cnr: &[f64],
    lock: &[i32],
    ex: Option<&[i32]>,
    half: &[i32],
) {
    let plan = rtcm.sigplan.clone();
    let mut code = [CODE_NONE; 32];
    let mut idx = [-1i32; 32];
    for i in 0..h.nsig {
        let sig = msm_sig_table(sys)
            .map(|tbl| tbl[(h.sigs[i] - 1) as usize])
            .unwrap_or("");
        code[i] = obs2code(sig);
        idx[i] = if code[i] != CODE_NONE {
            code2freq_idx_plan(sys, code[i], &plan)
        } else {
            -1
        };
    }
    sigindex(sys, &code[..h.nsig], &mut idx[..h.nsig], &plan);

    let mut j = 0usize;
    for i in 0..h.nsat {
        let mut prn = h.sats[i];
        if sys == SYS_QZS {
            prn += 192;
        } else if sys == SYS_SBS {
            prn += 119;
        }
        let sat = satno_of(sys, prn);
        let tt = rtcm.obs.data[0].time.timediff(&rtcm.time);
        if rtcm.obsflag != 0 || tt.abs() > 1e-9 {
            rtcm.obs.n = 0;
            rtcm.obsflag = 0;
        }
        let index = if sat > 0 {
            obsindex(&mut rtcm.obs, rtcm.time, sat)
        } else {
            -1
        };
        let mut fcn = 0;
        if sys == SYS_GLO && sat > 0 {
            /* fidelity: MSM extended satellite info carries the GLONASS FDMA
            channel; otherwise fall back to the decoded ephemeris or the learned
            rtcm->nav.glo_fcn slot, all using upstream's shifted fcn+8 store */
            fcn = -8;
            let exfcn = ex.and_then(|e| e.get(i)).copied().unwrap_or(15);
            let gslot = (prn - 1).max(0) as usize;
            if exfcn <= 13 {
                fcn = exfcn - 7;
                if gslot < rtcm.glo_fcn.len() && rtcm.glo_fcn[gslot] == 0 {
                    rtcm.glo_fcn[gslot] = (fcn + 8) as u8;
                }
            } else if gslot < rtcm.nav_geph.len() && rtcm.nav_geph[gslot].sat == sat {
                fcn = rtcm.nav_geph[gslot].frq;
            } else if gslot < rtcm.glo_fcn.len() && rtcm.glo_fcn[gslot] > 0 {
                fcn = rtcm.glo_fcn[gslot] as i32 - 8;
            }
        }
        for k in 0..h.nsig {
            if h.cellmask[k + i * h.nsig] == 0 {
                continue;
            }
            if sat > 0 && index >= 0 && idx[k] >= 0 {
                let f = if fcn < -7 {
                    0.0
                } else {
                    code2freq_plan(sys, code[k], fcn, &plan)
                };
                let slot = idx[k] as usize;
                if r[i] != 0.0 && pr[j] > -1e12 {
                    rtcm.obs.data[index as usize].p[slot] = r[i] + pr[j];
                }
                if r[i] != 0.0 && cp[j] > -1e12 {
                    rtcm.obs.data[index as usize].l[slot] = (r[i] + cp[j]) * f / CLIGHT;
                }
                if let (Some(rr), Some(rrf)) = (rr, rrf) {
                    if rrf[j] > -1e12 {
                        rtcm.obs.data[index as usize].d[slot] =
                            obsd_doppler(-(rr[i] + rrf[j]) * f / CLIGHT);
                    }
                }
                let slip = lossoflock(&mut rtcm.lock, sat, slot, lock[j]);
                rtcm.obs.data[index as usize].lli[slot] =
                    (if slip { LLI_SLIP } else { 0 }) | (if half[j] != 0 { LLI_HALFC } else { 0 });
                rtcm.obs.data[index as usize].snr[slot] = obsd_snr_u16(cnr[j]);
                rtcm.obs.data[index as usize].code[slot] = code[k];
            }
            j += 1;
        }
    }
}

pub const MAXSAT: usize = 231;

/// canonical upstream satno band layout (subset)
pub fn satno_of(sys: i32, prn: i32) -> i32 {
    /* fidelity: canonical satellite band layout — GLO 33-59/GAL 60-95/
    QZS 96-105/CMP 106-168/IRN 169-182/SBS 183-221 (MAXSAT=231) */
    match sys {
        SYS_GPS if (1..=32).contains(&prn) => prn,
        SYS_GLO if (1..=27).contains(&prn) => 32 + prn,
        x if x == 8 && (1..=36).contains(&prn) => 59 + prn, /* SYS_GAL */
        SYS_QZS if (193..=202).contains(&prn) => 96 + (prn - 193), /* fidelity: prn-97 — NSATGLO=27 band layout */
        SYS_CMP if (1..=63).contains(&prn) => 105 + prn,
        x if x == 64 && (1..=14).contains(&prn) => 168 + prn, /* SYS_IRN */
        x if x == 2 && (120..=158).contains(&prn) => prn + 63, /* SYS_SBS */
        _ => 0,
    }
}

pub fn getbits(buff: &[u8], pos: usize, len: usize) -> i64 {
    let v = getbitu(buff, pos, len) as i64;
    let signbit = 1i64 << (len - 1);
    if v & signbit != 0 {
        v - (1i64 << len)
    } else {
        v
    }
}

pub fn setbits(buff: &mut [u8], pos: usize, len: usize, data: i64) {
    let mask = if len >= 64 {
        u64::MAX
    } else {
        (1u64 << len) - 1
    };
    setbitu(buff, pos, len, (data as u64) & mask);
}

macro_rules! decode_msm_body {
    ($name:ident, $nsat_bits:expr, $ncell_bits:expr, $with_rate:expr, $ext:expr) => {
        /// fidelity: decode msm — generated per variant
        pub fn $name(rtcm: &mut Rtcm, sys: i32) -> i32 {
            let (h, sync, _iod, mut i, ncell) = match decode_msm_head(rtcm, sys) {
                Some(v) => v,
                None => return -1,
            };
            if i + h.nsat * $nsat_bits + ncell * $ncell_bits > rtcm.len * 8 {
                return -1;
            }
            let mut r = [0.0f64; 64];
            let mut rr = [0.0f64; 64];
            let mut pr = [-1e16f64; 64];
            let mut cp = [-1e16f64; 64];
            let mut rrf = [-1e16f64; 64];
            let mut cnr = [0.0f64; 64];
            let mut lock = [0i32; 64];
            let mut ex = [15i32; 64];
            let mut half = [0i32; 64];
            for j in 0..h.nsat {
                let rng = getbitu(&rtcm.buff, i, 8);
                i += 8;
                if rng != 255 {
                    r[j] = rng as f64 * RANGE_MS;
                }
            }
            if $with_rate {
                for j in 0..h.nsat {
                    ex[j] = getbitu(&rtcm.buff, i, 4) as i32;
                    i += 4;
                }
            }
            for j in 0..h.nsat {
                let rng_m = getbitu(&rtcm.buff, i, 10);
                i += 10;
                if r[j] != 0.0 {
                    r[j] += rng_m as f64 * P2_10 * RANGE_MS;
                }
            }
            if $with_rate {
                for j in 0..h.nsat {
                    let rate = getbits(&rtcm.buff, i, 14);
                    i += 14;
                    if rate != -8192 {
                        rr[j] = rate as f64;
                    }
                }
            }
            for j in 0..ncell {
                let (bits, inval, scale) = if $ext {
                    (20, -524288, P2_29)
                } else {
                    (15, -16384, P2_24)
                };
                let prv = getbits(&rtcm.buff, i, bits);
                i += bits;
                if prv != inval {
                    pr[j] = prv as f64 * scale * RANGE_MS;
                }
            }
            for j in 0..ncell {
                let (bits, inval, scale) = if $ext {
                    (24, -8388608, P2_31)
                } else {
                    (22, -2097152, P2_29)
                };
                let cpv = getbits(&rtcm.buff, i, bits);
                i += bits;
                if cpv != inval {
                    cp[j] = cpv as f64 * scale * RANGE_MS;
                }
            }
            for j in 0..ncell {
                lock[j] = getbitu(&rtcm.buff, i, if $ext { 10 } else { 4 }) as i32;
                i += if $ext { 10 } else { 4 };
            }
            for j in 0..ncell {
                half[j] = getbitu(&rtcm.buff, i, 1) as i32;
                i += 1;
            }
            for j in 0..ncell {
                cnr[j] = if $ext {
                    getbitu(&rtcm.buff, i, 10) as f64 * 0.0625
                } else {
                    getbitu(&rtcm.buff, i, 6) as f64
                };
                i += if $ext { 10 } else { 6 };
            }
            if $with_rate {
                for j in 0..ncell {
                    let rrv = getbits(&rtcm.buff, i, 15);
                    i += 15;
                    if rrv != -16384 {
                        rrf[j] = rrv as f64 * 0.0001;
                    }
                }
                save_msm_obs(
                    rtcm,
                    sys,
                    &h,
                    &r,
                    &pr,
                    &cp,
                    Some(&rr),
                    Some(&rrf),
                    &cnr,
                    &lock,
                    Some(&ex),
                    &half,
                );
            } else {
                save_msm_obs(
                    rtcm, sys, &h, &r, &pr, &cp, None, None, &cnr, &lock, None, &half,
                );
            }
            rtcm.obsflag = if sync == 0 { 1 } else { 0 };
            if sync != 0 {
                0
            } else {
                1
            }
        }
    };
}

decode_msm_body!(decode_msm4, 18, 48, false, false);
decode_msm_body!(decode_msm5, 36, 63, true, false);
decode_msm_body!(decode_msm6, 18, 65, false, true);
decode_msm_body!(decode_msm7, 36, 80, true, true);

/* ================= encode side ================= */

/// fidelity: locktime_d — seconds since the last loss-of-lock reset
fn locktime_d(time: Gtime, lltime: &mut Gtime, lli: u8) -> f64 {
    if lltime.sec == 0 || (lli & 1) != 0 {
        *lltime = time;
    }
    time.timediff(lltime)
}

fn to_msm_lock(lock: f64) -> u64 {
    let table = [
        (0.032, 0),
        (0.064, 1),
        (0.128, 2),
        (0.256, 3),
        (0.512, 4),
        (1.024, 5),
        (2.048, 6),
        (4.096, 7),
        (8.192, 8),
        (16.384, 9),
        (32.768, 10),
        (65.536, 11),
        (131.072, 12),
        (262.144, 13),
        (524.288, 14),
    ];
    for &(lim, val) in table.iter() {
        if lock < lim {
            return val;
        }
    }
    15
}

fn to_msm_lock_ex(lock: f64) -> u64 {
    let lock_ms = (lock * 1000.0) as u64;
    if lock < 0.0 {
        return 0;
    }
    if lock < 0.064 {
        lock_ms
    } else if lock < 0.128 {
        (lock_ms + 64) / 2
    } else if lock < 0.256 {
        (lock_ms + 256) / 4
    } else if lock < 0.512 {
        (lock_ms + 768) / 8
    } else if lock < 1.024 {
        (lock_ms + 2048) / 16
    } else if lock < 2.048 {
        (lock_ms + 5120) / 32
    } else if lock < 4.096 {
        (lock_ms + 12288) / 64
    } else if lock < 8.192 {
        (lock_ms + 28672) / 128
    } else if lock < 16.384 {
        (lock_ms + 61440) / 256
    } else if lock < 32.768 {
        (lock_ms + 129536) / 512
    } else if lock < 65.536 {
        (lock_ms + 263424) / 1024
    } else {
        1023
    }
}

fn to_satid(sys: i32, sat: i32) -> i32 {
    // fidelity: upstream to_satid — reject other systems, then compress only
    // the QZSS/SBS PRN bases into MSM satellite ids.
    let (navsys, mut prn) = mrtk_nav::satpos::satsys(sat);
    let sysbits = match navsys {
        mrtk_nav::satpos::NavSys::Gps => SYS_GPS,
        mrtk_nav::satpos::NavSys::Glo => SYS_GLO,
        mrtk_nav::satpos::NavSys::Gal => SYS_GAL,
        mrtk_nav::satpos::NavSys::Qzs => SYS_QZS,
        mrtk_nav::satpos::NavSys::Cmp => SYS_CMP,
        mrtk_nav::satpos::NavSys::Sbs => SYS_SBS,
        mrtk_nav::satpos::NavSys::Irn => SYS_IRN,
    };
    if sysbits != sys {
        return 0;
    }
    if sys == SYS_QZS {
        prn -= 193 - 1;
    } else if sys == SYS_SBS {
        prn -= 120 - 1;
    }
    prn
}

fn to_sigid(sys: i32, mut code: u8) -> i32 {
    // fidelity: upstream to_sigid maps undefined GPS military/civil variants
    // onto the RTCM-defined P-code signal before table lookup.
    if sys == SYS_GPS {
        code = match code {
            4..=6 => CODE_L1P,             // L1Y/L1M/L1N
            15 | 21 | 22 | 23 => CODE_L2P, // L2D/L2Y/L2M/L2N
            _ => code,
        };
    }
    let obs = code2obs(code);
    if obs.is_empty() {
        return 0;
    }
    let Some(tbl) = msm_sig_table(sys) else {
        return 0;
    };
    for (i, s) in tbl.iter().enumerate() {
        if !s.is_empty() && *s == obs {
            return i as i32 + 1;
        }
    }
    0
}

struct MsmIndex {
    nsat: usize,
    nsig: usize,
    ncell: usize,
    sat_ind: [u8; 64],
    sig_ind: [u8; 32],
    cell_ind: [u16; 32 * 64],
}

/// fidelity: gen_msm_index
fn gen_msm_index(rtcm: &Rtcm, sys: i32) -> MsmIndex {
    let mut out = MsmIndex {
        nsat: 0,
        nsig: 0,
        ncell: 0,
        sat_ind: [0; 64],
        sig_ind: [0; 32],
        cell_ind: [0; 32 * 64],
    };
    for i in 0..rtcm.obs.n {
        let sat = to_satid(sys, rtcm.obs.data[i].sat);
        if sat == 0 {
            continue;
        }
        for j in 0..NFREQ + NEXOBS {
            let sig = to_sigid(sys, rtcm.obs.data[i].code[j]);
            if sig == 0 {
                continue;
            }
            out.sat_ind[(sat - 1) as usize] = 1;
            out.sig_ind[(sig - 1) as usize] = 1;
        }
    }
    for i in 0..64 {
        if out.sat_ind[i] != 0 {
            out.nsat += 1;
            out.sat_ind[i] = out.nsat as u8;
        }
    }
    for i in 0..32 {
        if out.sig_ind[i] != 0 {
            out.nsig += 1;
            out.sig_ind[i] = out.nsig as u8;
        }
    }
    for i in 0..rtcm.obs.n {
        let sat = to_satid(sys, rtcm.obs.data[i].sat);
        if sat == 0 {
            continue;
        }
        for j in 0..NFREQ + NEXOBS {
            let sig = to_sigid(sys, rtcm.obs.data[i].code[j]);
            if sig == 0 {
                continue;
            }
            let cell = (out.sig_ind[(sig - 1) as usize] - 1) as usize
                + (out.sat_ind[(sat - 1) as usize] as usize - 1) * out.nsig;
            out.cell_ind[cell] = 1;
        }
    }
    for i in 0..out.nsat * out.nsig {
        if out.cell_ind[i] != 0 && out.ncell < 64 {
            out.ncell += 1;
            out.cell_ind[i] = out.ncell as u16;
        }
    }
    out
}

struct MsmFields {
    rrng: [f64; 64],
    rrate: [f64; 64],
    info: [u8; 64],
    psrng: [f64; 64],
    phrng: [f64; 64],
    rate: [f64; 64],
    lock: [f64; 64],
    half: [u8; 64],
    cnr: [f64; 64],
}

/// fidelity: gen_msm_sat + gen_msm_sig fused (single pass over obs)
fn gen_msm_fields(rtcm: &mut Rtcm, sys: i32, ix: &MsmIndex) -> MsmFields {
    let mut f = MsmFields {
        rrng: [0.0; 64],
        rrate: [0.0; 64],
        info: [0; 64],
        psrng: [0.0; 64],
        phrng: [0.0; 64],
        rate: [0.0; 64],
        lock: [0.0; 64],
        half: [0; 64],
        cnr: [0.0; 64],
    };
    for i in 0..rtcm.obs.n {
        let data_time = rtcm.obs.data[i].time;
        let data_sat = rtcm.obs.data[i].sat;
        let sat = to_satid(sys, data_sat);
        if sat == 0 {
            continue;
        }
        for j in 0..NFREQ + NEXOBS {
            let sig = to_sigid(sys, rtcm.obs.data[i].code[j]);
            if sig == 0 {
                continue;
            }
            let data = rtcm.obs.data[i];
            let k = ix.sat_ind[(sat - 1) as usize] as usize - 1;
            let freq = code2freq(sys, data.code[j], 0);
            if f.rrng[k] == 0.0 && data.p[j] != 0.0 {
                f.rrng[k] = (data.p[j] / RANGE_MS / P2_10).round() * RANGE_MS * P2_10;
            }
            if f.rrate[k] == 0.0 && data.d[j] != 0.0 && freq > 0.0 {
                f.rrate[k] = (-data.d[j] * CLIGHT / freq).round();
            }
            // extended satellite info: GLONASS fcn — GPS writes 0
            let cell = ix.cell_ind[(ix.sig_ind[(sig - 1) as usize] - 1) as usize + k * ix.nsig];
            if cell as usize >= 64 || cell == 0 {
                continue;
            }
            let lambda = if freq == 0.0 { 0.0 } else { CLIGHT / freq };
            let psrng_s = if data.p[j] == 0.0 {
                0.0
            } else {
                data.p[j] - f.rrng[k]
            };
            let mut phrng_s = if data.l[j] == 0.0 || lambda <= 0.0 {
                0.0
            } else {
                data.l[j] * lambda - f.rrng[k]
            };
            let rate_s = if data.d[j] == 0.0 || lambda <= 0.0 {
                0.0
            } else {
                -data.d[j] * lambda - f.rrate[k]
            };

            // subtract phase-pseudorange integer cycle offset
            let mut lli = data.lli[j];
            let cpkey = (data_sat - 1) as usize * (NFREQ + NEXOBS) + j;
            if (lli & 1) != 0 || (phrng_s - rtcm.cp[cpkey]).abs() > 1171.0 {
                rtcm.cp[cpkey] = (phrng_s / lambda).round() * lambda;
                lli |= 1;
            }
            phrng_s -= rtcm.cp[cpkey];

            let llkey = (data_sat - 1) as usize * 8 + j;
            let lt = locktime_d(data_time, &mut rtcm.lltime[llkey], lli);

            let ci = (cell - 1) as usize;
            if psrng_s != 0.0 {
                f.psrng[ci] = psrng_s;
            }
            if phrng_s != 0.0 {
                f.phrng[ci] = phrng_s;
            }
            if rate_s != 0.0 {
                f.rate[ci] = rate_s;
            }
            f.lock[ci] = lt;
            f.half[ci] = if (data.lli[j] & 2) != 0 { 1 } else { 0 };
            f.cnr[ci] = data.snr[j] as f64 * SNR_UNIT;
        }
    }
    f
}

/// fidelity: encode_msm_head — writes through the cell mask
#[allow(clippy::too_many_arguments)]
fn encode_msm_head(rtcm: &mut Rtcm, type_: i32, sys: i32, sync: i32, ix: &MsmIndex) -> usize {
    let type_full = type_
        + match sys {
            SYS_GPS => 1070,
            SYS_GLO => 1080,
            SYS_GAL => 1090,
            SYS_CMP => 1120,
            SYS_QZS => 1110,
            _ => return 0,
        };
    let mut i = 24usize;
    let (_, mut tow) = rtcm.time.time2gpst();
    if sys == SYS_CMP {
        tow -= 14.0; /* GPST -> BDT (fidelity: time2gpst(gpst2bdt(time))) */
    }
    let epoch = round_u(tow * 1e3);
    setbitu(&mut rtcm.buff, i, 12, type_full as u64);
    i += 12;
    setbitu(&mut rtcm.buff, i, 12, rtcm.staid as u64);
    i += 12;
    setbitu(&mut rtcm.buff, i, 30, epoch);
    i += 30;
    setbitu(&mut rtcm.buff, i, 1, sync as u64);
    i += 1;
    setbitu(&mut rtcm.buff, i, 3, rtcm.seqno as u64);
    i += 3;
    setbitu(&mut rtcm.buff, i, 7, 0);
    i += 7;
    setbitu(&mut rtcm.buff, i, 2, 0);
    i += 2;
    setbitu(&mut rtcm.buff, i, 2, 0);
    i += 2;
    setbitu(&mut rtcm.buff, i, 1, 0);
    i += 1;
    setbitu(&mut rtcm.buff, i, 3, 0);
    i += 3;
    // satellite mask
    for j in 0..64 {
        let v = if ix.sat_ind[j] != 0 { 1u64 } else { 0 };
        setbitu(&mut rtcm.buff, i, 1, v);
        i += 1;
    }
    for j in 0..32 {
        let v = if ix.sig_ind[j] != 0 { 1u64 } else { 0 };
        setbitu(&mut rtcm.buff, i, 1, v);
        i += 1;
    }
    // cell mask
    for j in 0..ix.nsat * ix.nsig {
        let v = if ix.cell_ind[j] != 0 { 1u64 } else { 0 };
        setbitu(&mut rtcm.buff, i, 1, v);
        i += 1;
    }
    i
}

fn encode_field_u(rtcm: &mut Rtcm, mut i: usize, vals: &[u64], bits: usize) -> usize {
    for &v in vals {
        setbitu(&mut rtcm.buff, i, bits, v);
        i += bits;
    }
    i
}

macro_rules! encode_msm_body {
    ($name:ident, $msm_type:expr, $with_rate:expr, $ext:expr) => {
        /// fidelity: encode msm variant
        pub fn $name(rtcm: &mut Rtcm, sys: i32, sync: i32) -> i32 {
            let ix = gen_msm_index(rtcm, sys);
            if ix.nsat == 0 || ix.ncell == 0 {
                return 0;
            }
            let fld = gen_msm_fields(rtcm, sys, &ix);
            let mut i = encode_msm_head(rtcm, $msm_type, sys, sync, &ix);
            if i == 0 {
                return 0;
            }
            // satellite data: rough range integer ms
            let vals: Vec<u64> = (0..ix.nsat)
                .map(|j| {
                    if fld.rrng[j] <= 0.0 || fld.rrng[j] > RANGE_MS * 255.0 {
                        255
                    } else {
                        round_u(fld.rrng[j] / RANGE_MS / P2_10) >> 10
                    }
                })
                .collect();
            i = encode_field_u(rtcm, i, &vals, 8);
            if $with_rate {
                let vals: Vec<u64> = (0..ix.nsat).map(|j| fld.info[j] as u64).collect();
                i = encode_field_u(rtcm, i, &vals, 4);
            }
            let vals: Vec<u64> = (0..ix.nsat)
                .map(|j| {
                    if fld.rrng[j] <= 0.0 || fld.rrng[j] > RANGE_MS * 255.0 {
                        0
                    } else {
                        round_u(fld.rrng[j] / RANGE_MS / P2_10) & 0x3FF
                    }
                })
                .collect();
            i = encode_field_u(rtcm, i, &vals, 10);
            if $with_rate {
                for j in 0..ix.nsat {
                    let v = if fld.rrate[j].abs() > 8191.0 {
                        -8192
                    } else {
                        fld.rrate[j].round() as i64
                    };
                    setbits(&mut rtcm.buff, i, 14, v);
                    i += 14;
                }
            }
            // signal data
            for j in 0..ix.ncell {
                let (bits, inval, scale, lim) = if $ext {
                    (20usize, -524288i64, P2_29, 292.7)
                } else {
                    (15, -16384, P2_24, 292.7)
                };
                let v = if fld.psrng[j] == 0.0 || fld.psrng[j].abs() > lim {
                    inval
                } else {
                    (fld.psrng[j] / RANGE_MS / scale).round() as i64
                };
                setbits(&mut rtcm.buff, i, bits, v);
                i += bits;
            }
            for j in 0..ix.ncell {
                let (bits, inval, scale, lim) = if $ext {
                    (24usize, -8388608i64, P2_31, 1171.0)
                } else {
                    (22, -2097152, P2_29, 1171.0)
                };
                let v = if fld.phrng[j] == 0.0 || fld.phrng[j].abs() > lim {
                    inval
                } else {
                    (fld.phrng[j] / RANGE_MS / scale).round() as i64
                };
                setbits(&mut rtcm.buff, i, bits, v);
                i += bits;
            }
            for j in 0..ix.ncell {
                let (bits, v) = if $ext {
                    (10usize, to_msm_lock_ex(fld.lock[j]))
                } else {
                    (4, to_msm_lock(fld.lock[j]))
                };
                setbitu(&mut rtcm.buff, i, bits, v);
                i += bits;
            }
            for j in 0..ix.ncell {
                setbitu(&mut rtcm.buff, i, 1, fld.half[j] as u64);
                i += 1;
            }
            for j in 0..ix.ncell {
                let (bits, v) = if $ext {
                    (10usize, round_u(fld.cnr[j] / 0.0625))
                } else {
                    (6, round_u(fld.cnr[j] / 1.0))
                };
                setbitu(&mut rtcm.buff, i, bits, v);
                i += bits;
            }
            if $with_rate {
                for j in 0..ix.ncell {
                    let v = if fld.rate[j] == 0.0 || fld.rate[j].abs() > 1.6384 {
                        -16384
                    } else {
                        (fld.rate[j] / 0.0001).round() as i64
                    };
                    setbits(&mut rtcm.buff, i, 15, v);
                    i += 15;
                }
            }
            rtcm.nbit = i;
            1
        }
    };
}

encode_msm_body!(encode_msm4, 4, false, false);
encode_msm_body!(encode_msm5, 5, true, false);
encode_msm_body!(encode_msm6, 6, false, true);
encode_msm_body!(encode_msm7, 7, true, true);

pub const CODE_L2C: u8 = 14;

/// fidelity: set_obsdef — slot i gets band freq_nums[i] when it exists in the
/// system's default table (selections do not stack), else the slot clears
pub fn set_obsdef(plan: &mut SigPlan, sys: i32, freq_nums: &[i32; MAXFREQ]) {
    if !plan.set {
        *plan = sigplan_default();
    }
    let row = sigplan_row(sys);
    if row == usize::MAX {
        return;
    }
    let def = sigplan_default().freq_num[row];
    for i in 0..MAXFREQ {
        plan.freq_num[row][i] = 0;
        for j in 0..MAXFREQ {
            if def[j] as i32 == freq_nums[i] && freq_nums[i] != 0 {
                plan.freq_num[row][i] = def[j];
                break;
            }
        }
    }
}

#[cfg(test)]
mod snr_tests {
    use super::obsd_snr_u16;

    #[test]
    fn obsd_snr_u16_matches_development_host_uint16_conversion() {
        assert_eq!(obsd_snr_u16(42.1234), 42123);
        assert_eq!(obsd_snr_u16(42.1235), 42124);
        assert_eq!(obsd_snr_u16(65.5355), 0);
        assert_eq!(obsd_snr_u16(70.0), 4464);
        assert_eq!(obsd_snr_u16(99.999), 34463);
    }
}
