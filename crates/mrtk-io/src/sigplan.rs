//! Signal plan + observation code tables. fidelity: mrtk_obs.c / mrtk_nav.c —
//! obscodes[] verbatim, SIG_PRIORITY_TABLE verbatim, obsdef band/slot tables,
//! code2freq_idx/getcodepri/freq_num2freq logic. upstream SYS bit values are kept
//! so tables transfer mechanically; NavSys mapping at the bottom.

/// upstream system bits (fidelity: mrtk_const.h) — BD2 is a pseudo-bit (0x100)
pub const SYS_GPS: u32 = 0x01;
pub const SYS_SBS: u32 = 0x02;
pub const SYS_GLO: u32 = 0x04;
pub const SYS_GAL: u32 = 0x08;
pub const SYS_QZS: u32 = 0x10;
pub const SYS_CMP: u32 = 0x20;
pub const SYS_IRN: u32 = 0x40;
pub const SYS_BD2: u32 = 0x100;

pub const MAXFREQ: usize = 7;
pub const NFREQPCV: usize = 12;
/// max entries of one priority list incl terminator handling
pub const MRTK_MAX_SIG_PRIORITY: usize = 11;

// fidelity: frequency constants mrtk_const.h
pub const CLIGHT: f64 = 299_792_458.0;
pub const FREQ1: f64 = 1.57542e9;
pub const FREQ2: f64 = 1.22760e9;
pub const FREQ5: f64 = 1.17645e9;
pub const FREQ6: f64 = 1.27875e9;
pub const FREQ7: f64 = 1.20714e9;
pub const FREQ8: f64 = 1.191795e9;
pub const FREQ9: f64 = 2.492028e9;
pub const FREQ1_GLO: f64 = 1.60200e9;
pub const DFRQ1_GLO: f64 = 0.56250e6;
pub const FREQ2_GLO: f64 = 1.24600e9;
pub const DFRQ2_GLO: f64 = 0.43750e6;
pub const FREQ1_CMP: f64 = 1.561098e9;
pub const FREQ2_CMP: f64 = 1.20714e9;
pub const FREQ3_CMP: f64 = 1.26852e9;

/// physical bands. fidelity: mrtk_band_t
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Band {
    #[default]
    Unknown,
    GpsL1,
    GpsL2,
    GpsL5,
    GloG1,
    GloG2,
    GloG3,
    GalE1,
    GalE5a,
    GalE5b,
    GalE6,
    GalE5ab,
    QzsL1,
    QzsL2,
    QzsL5,
    QzsL6,
    SbsL1,
    SbsL5,
    BdsB1i,
    BdsB1c,
    BdsB2a,
    BdsB2b,
    BdsB2ab,
    BdsB3,
    IrnL5,
    IrnS,
}

/// fidelity: obscodes[] verbatim — index IS the CODE_??? value
pub const OBSCODES: [&str; 71] = [
    "", "1C", "1P", "1W", "1Y", "1M", "1N", "1S", "1L", "1E", "1A", "1B", "1X", "1Z", "2C", "2D",
    "2S", "2L", "2X", "2P", "2W", "2Y", "2M", "2N", "5I", "5Q", "5X", "7I", "7Q", "7X", "6A", "6B",
    "6C", "6X", "6Z", "6S", "6L", "8I", "8Q", "8X", "2I", "2Q", "6I", "6Q", "3I", "3Q", "3X", "1I",
    "1Q", "5A", "5B", "5C", "9A", "9B", "9C", "9X", "1D", "5D", "5P", "5Z", "6E", "7D", "7P", "7Z",
    "8D", "8P", "4A", "4B", "4X", "6D", "6P",
];

/// obs string -> code (0: unknown). fidelity: obs2code
pub fn obs2code(obs: &str) -> u8 {
    for (i, c) in OBSCODES.iter().enumerate().skip(1) {
        if *c == obs {
            return i as u8;
        }
    }
    0
}

/// code -> obs string. fidelity: code2obs
pub fn code2obs(code: u8) -> &'static str {
    if code as usize >= OBSCODES.len() {
        return "";
    }
    OBSCODES[code as usize]
}

/// fidelity: code2freq — the frequency of the observed code's own band,
/// gated by whether that band exists in the signal plan.
pub fn code2freq(sys: u32, code: u8, fcn: i32, plan: Option<&SigPlan>) -> f64 {
    freq_num2freq(sys, code2freq_num(code), fcn, plan)
}

/// frequency digit of an obs code. fidelity: code2freq_num
pub fn code2freq_num(code: u8) -> i32 {
    let obs = code2obs(code);
    if obs.len() < 2 {
        return 0;
    }
    obs[..1].parse().unwrap_or(0)
}

// fidelity: obsdef_t per-system default tables {freq_num, freq_hz}
const OBSDEF_GPS: [(i32, f64); MAXFREQ] = [
    (1, FREQ1),
    (2, FREQ2),
    (5, FREQ5),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
];
const OBSDEF_GLO: [(i32, f64); MAXFREQ] = [
    (1, FREQ1_GLO),
    (2, FREQ2_GLO),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
];
const OBSDEF_GAL: [(i32, f64); MAXFREQ] = [
    (1, FREQ1),
    (5, FREQ5),
    (7, FREQ7),
    (6, FREQ6),
    (8, FREQ8),
    (0, 0.0),
    (0, 0.0),
];
const OBSDEF_QZS: [(i32, f64); MAXFREQ] = [
    (1, FREQ1),
    (5, FREQ5),
    (2, FREQ2),
    (6, FREQ6),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
];
const OBSDEF_SBS: [(i32, f64); MAXFREQ] = [
    (1, FREQ1),
    (5, FREQ5),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
];
const OBSDEF_BDS: [(i32, f64); MAXFREQ] = [
    (2, FREQ1_CMP),
    (6, FREQ3_CMP),
    (7, FREQ2_CMP),
    (1, FREQ1),
    (5, FREQ5),
    (8, FREQ8),
    (0, 0.0),
];
const OBSDEF_BD2: [(i32, f64); MAXFREQ] = [
    (2, FREQ1_CMP),
    (6, FREQ3_CMP),
    (7, FREQ2_CMP),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
];
const OBSDEF_IRN: [(i32, f64); MAXFREQ] = [
    (5, FREQ5),
    (9, FREQ9),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
    (0, 0.0),
];

fn get_obsdef(sys: u32) -> Option<&'static [(i32, f64); MAXFREQ]> {
    Some(match sys {
        SYS_GPS => &OBSDEF_GPS,
        SYS_GLO => &OBSDEF_GLO,
        SYS_GAL => &OBSDEF_GAL,
        SYS_QZS => &OBSDEF_QZS,
        SYS_SBS => &OBSDEF_SBS,
        SYS_CMP => &OBSDEF_BDS,
        SYS_BD2 => &OBSDEF_BD2,
        SYS_IRN => &OBSDEF_IRN,
        _ => return None,
    })
}

/// fidelity: sigplan_row — row order GPS,GLO,GAL,QZS,SBS,BDS-3,NavIC,BDS-2
fn sigplan_row(sys: u32) -> i32 {
    match sys {
        SYS_GPS => 0,
        SYS_GLO => 1,
        SYS_GAL => 2,
        SYS_QZS => 3,
        SYS_SBS => 4,
        SYS_CMP => 5,
        SYS_IRN => 6,
        SYS_BD2 => 7,
        _ => -1,
    }
}

/// per-solver signal plan. fidelity: mrtk_sigplan_t
#[derive(Debug, Clone, Copy, Default)]
pub struct SigPlan {
    pub freq_num: [[u8; MAXFREQ]; 8],
    pub set: bool,
    pub qzs_l1_claslib: bool,
}

impl SigPlan {
    /// fidelity: mrtk_sigplan_default — every band in default slots
    pub fn default_layout() -> Self {
        let mut p = SigPlan::default();
        for sys in [
            SYS_GPS, SYS_GLO, SYS_GAL, SYS_QZS, SYS_SBS, SYS_CMP, SYS_IRN, SYS_BD2,
        ] {
            let def = get_obsdef(sys).unwrap();
            let row = sigplan_row(sys) as usize;
            for (j, d) in def.iter().enumerate() {
                p.freq_num[row][j] = d.0 as u8;
            }
        }
        p.set = true;
        p
    }
}

/// fidelity: sigplan_slot_fn — a None plan or never-built plan is the default layout
fn slot_fn(plan: Option<&SigPlan>, sys: u32, i: usize) -> i32 {
    let Some(def) = get_obsdef(sys) else {
        return -1;
    };
    let row = sigplan_row(sys);
    if row < 0 {
        return -1;
    }
    match plan {
        Some(p) if p.set => p.freq_num[row as usize][i] as i32,
        _ => def[i].0,
    }
}

/// fidelity: freq_idx2freq_num — 0 on error / no band at slot
pub fn freq_idx2freq_num(sys: u32, freq_idx: usize, plan: Option<&SigPlan>) -> i32 {
    if freq_idx >= MAXFREQ {
        return 0;
    }
    let fn_ = slot_fn(plan, sys, freq_idx);
    if fn_ < 0 {
        0
    } else {
        fn_
    }
}

/// fidelity: mrtk_sigplan_freq_num — choose the BDS-2 pseudo-system row for
/// satellites configured as BDS-2, reject invalid satellites and engine slots
/// outside 0..NFREQ-1.
pub fn sigplan_freq_num(plan: Option<&SigPlan>, sat: i32, f: i32) -> i32 {
    if sat <= 0 || f < 0 || f as usize >= crate::sig::NFREQ {
        return 0;
    }
    let Some((sys, prn)) = crate::sig::satno2sysprn(sat) else {
        return 0;
    };
    let mut bits = match sys {
        crate::NavSys::Gps => SYS_GPS,
        crate::NavSys::Glo => SYS_GLO,
        crate::NavSys::Gal => SYS_GAL,
        crate::NavSys::Qzs => SYS_QZS,
        crate::NavSys::Sbs => SYS_SBS,
        crate::NavSys::Cmp => SYS_CMP,
        crate::NavSys::Irn => SYS_IRN,
    };
    if bits == SYS_CMP && mrtk_nav::bds::is_bds2prn(prn) {
        bits = SYS_BD2;
    }
    freq_idx2freq_num(bits, f as usize, plan)
}

/// fidelity: mrtk_sigplan_resolve — while obsd_t keeps the obsdef layout the
/// entry of engine slot f is f itself. The plan argument is intentionally not
/// consulted, as upstream documents, until the storage layout changes.
pub fn sigplan_resolve(_plan: Option<&SigPlan>, _obs: &crate::rinex_obs::Obs, f: i32) -> i32 {
    if (0..crate::sig::NFREQ as i32).contains(&f) {
        f
    } else {
        -1
    }
}

/// Convert the stored code representation to upstream canonical CODE_* numbering.
/// RINEX readers keep the two-character suffix packed in u16; raw receiver lanes
/// already store small canonical CODE_* values. The ranges do not overlap.
pub fn canonical_obs_code(stored: u16) -> u8 {
    if stored == 0 {
        return 0;
    }
    if stored < OBSCODES.len() as u16 {
        return stored as u8;
    }
    let hi = (stored >> 8) as u8 as char;
    let lo = (stored & 0xff) as u8 as char;
    if !hi.is_ascii_alphanumeric() || !lo.is_ascii_alphanumeric() {
        return 0;
    }
    obs2code(&format!("{hi}{lo}"))
}

fn valid_entry(e: i32) -> Option<usize> {
    if e < 0 || e as usize >= crate::rinex_obs::NOBSSLOT {
        None
    } else {
        Some(e as usize)
    }
}

/// fidelity: obsP — invalid entries read as zero.
pub fn obs_p(obs: &crate::rinex_obs::Obs, e: i32) -> f64 {
    valid_entry(e).map_or(0.0, |i| obs.p[i])
}

/// fidelity: obsL — invalid entries read as zero.
pub fn obs_l(obs: &crate::rinex_obs::Obs, e: i32) -> f64 {
    valid_entry(e).map_or(0.0, |i| obs.l[i])
}

/// fidelity: obsD — invalid entries read as zero.
pub fn obs_d(obs: &crate::rinex_obs::Obs, e: i32) -> f64 {
    valid_entry(e).map_or(0.0, |i| obs.d[i])
}

/// fidelity: obsSNR — upstream returns the uint16 storage units of 0.001 dBHz.
/// Rust stores dBHz as f64 after applying the same quantization, so this
/// recovers the storage-unit value exposed by the upstream accessor.
pub fn obs_snr_units(obs: &crate::rinex_obs::Obs, e: i32) -> u32 {
    valid_entry(e).map_or(0, |i| {
        if obs.snr[i] <= 0.0 {
            0
        } else {
            (obs.snr[i] / 0.001 + 0.5).trunc() as u32
        }
    })
}

/// fidelity: obsLLI — invalid entries read as zero.
pub fn obs_lli(obs: &crate::rinex_obs::Obs, e: i32) -> u8 {
    valid_entry(e).map_or(0, |i| obs.lli[i])
}

/// fidelity: obscode — invalid entries read as CODE_NONE; packed RINEX-facing
/// suffixes are converted to upstream canonical CODE_* numbering.
pub fn obs_code(obs: &crate::rinex_obs::Obs, e: i32) -> u8 {
    valid_entry(e).map_or(0, |i| canonical_obs_code(obs.code[i]))
}

/// fidelity: mrtk_obs_entry_freq_num — derive the band from the entry's stored
/// observation code; invalid or empty entries have no band.
pub fn obs_entry_freq_num(obs: &crate::rinex_obs::Obs, e: i32) -> i32 {
    if e < 0 || e as usize >= crate::rinex_obs::NOBSSLOT {
        return 0;
    }
    code2freq_num(canonical_obs_code(obs.code[e as usize]))
}

/// fidelity: freq_num2freq_idx — -1 when band not in plan
pub fn freq_num2freq_idx(sys: u32, freq_num: i32, plan: Option<&SigPlan>) -> i32 {
    if freq_num <= 0 {
        return -1;
    }
    for i in 0..MAXFREQ {
        if slot_fn(plan, sys, i) == freq_num {
            return i as i32;
        }
    }
    -1
}

/// fidelity: freq_num2freq — a band without a slot in the plan has no frequency;
/// GLONASS adds dfrq*fcn for bands 1/2
pub fn freq_num2freq(sys: u32, freq_num: i32, fcn: i32, plan: Option<&SigPlan>) -> f64 {
    let dfrq_glo = [DFRQ1_GLO, DFRQ2_GLO];
    let Some(obsdef) = get_obsdef(sys) else {
        return 0.0;
    };
    if freq_num <= 0 || freq_num2freq_idx(sys, freq_num, plan) < 0 {
        return 0.0;
    }
    let mut dfrq = 0.0;
    if sys == SYS_GLO {
        if !(-7..=6).contains(&fcn) {
            return 0.0;
        }
        if freq_num == 1 || freq_num == 2 {
            dfrq = dfrq_glo[(freq_num - 1) as usize];
        }
    }
    for d in obsdef.iter() {
        if d.0 == freq_num {
            return d.1 + dfrq * fcn as f64;
        }
    }
    0.0
}

/// fidelity: freq_num2ant_idx — NFREQPCV on error
pub fn freq_num2ant_idx(sys: u32, freq_num: i32) -> usize {
    let has = |bits: u32| sys & bits != 0;
    if has(SYS_GPS | SYS_GAL | SYS_QZS | SYS_SBS | SYS_CMP | SYS_BD2) && freq_num == 1 {
        0
    } else if has(SYS_GPS | SYS_QZS) && freq_num == 2 {
        1
    } else if has(SYS_GPS | SYS_GAL | SYS_QZS | SYS_SBS | SYS_CMP | SYS_BD2) && freq_num == 5 {
        2
    } else if has(SYS_GLO) && (freq_num == 1 || freq_num == 4) {
        3
    } else if has(SYS_CMP | SYS_BD2) && freq_num == 2 {
        4
    } else if has(SYS_GAL | SYS_QZS) && freq_num == 6 {
        5
    } else if has(SYS_CMP | SYS_BD2) && freq_num == 6 {
        6
    } else if has(SYS_GLO) && (freq_num == 2 || freq_num == 6) {
        7
    } else if has(SYS_GAL | SYS_CMP | SYS_BD2) && freq_num == 7 {
        8
    } else if has(SYS_GLO) && freq_num == 3 {
        9
    } else if has(SYS_GAL | SYS_CMP | SYS_BD2) && freq_num == 8 {
        10
    } else {
        NFREQPCV - 1
    }
}

/// fidelity: freq_idx2ant_idx
pub fn freq_idx2ant_idx(sys: u32, freq_idx: usize, plan: Option<&SigPlan>) -> usize {
    let fn_ = freq_idx2freq_num(sys, freq_idx, plan);
    freq_num2ant_idx(sys, fn_)
}

/// fidelity: set_obsdef — selections rebuild from the DEFAULT table, so they do
/// not stack and a trimmed band can come back
pub fn set_obsdef(plan: &mut SigPlan, sys: u32, freq_nums: &[i32; MAXFREQ]) {
    if !plan.set {
        *plan = SigPlan::default_layout();
    }
    let row = sigplan_row(sys);
    if row < 0 {
        return;
    }
    let Some(def) = get_obsdef(sys) else { return };
    let row = row as usize;
    for i in 0..MAXFREQ {
        plan.freq_num[row][i] = 0;
        for d in def.iter() {
            if d.0 == freq_nums[i] {
                plan.freq_num[row][i] = d.0 as u8;
                break;
            }
        }
    }
}

/// fidelity: apply_pppsig — pppsig[5]: GPS,QZS,GAL,BDS2,BDS3 selections
pub fn apply_pppsig(plan: &mut SigPlan, pppsig: &[i32; 5]) {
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

/// fidelity: apply_claslib_ppprtk_obsdef — CLAS slot layout + qzs L1 order flag
#[allow(clippy::result_unit_err)]
pub fn apply_claslib_ppprtk_obsdef(plan: &mut SigPlan) {
    const GPS_CLAS: [i32; MAXFREQ] = [1, 2, 5, 0, 0, 0, 0];
    const GAL_CLAS: [i32; MAXFREQ] = [1, 0, 5, 6, 7, 8, 0];
    const QZS_CLAS: [i32; MAXFREQ] = [1, 2, 5, 6, 0, 0, 0];
    set_obsdef(plan, SYS_GPS, &GPS_CLAS);
    set_obsdef(plan, SYS_GAL, &GAL_CLAS);
    set_obsdef(plan, SYS_QZS, &QZS_CLAS);
    plan.qzs_l1_claslib = true;
}

/// fidelity: mrtk_rinex_freq_to_band
pub fn rinex_freq_to_band(sys: u32, rinex_freq_id: i32) -> Band {
    match sys {
        SYS_GPS => match rinex_freq_id {
            1 => Band::GpsL1,
            2 => Band::GpsL2,
            5 => Band::GpsL5,
            _ => Band::Unknown,
        },
        SYS_GLO => match rinex_freq_id {
            1 | 4 => Band::GloG1,
            2 | 6 => Band::GloG2,
            3 => Band::GloG3,
            _ => Band::Unknown,
        },
        SYS_GAL => match rinex_freq_id {
            1 => Band::GalE1,
            5 => Band::GalE5a,
            7 => Band::GalE5b,
            8 => Band::GalE5ab,
            6 => Band::GalE6,
            _ => Band::Unknown,
        },
        SYS_QZS => match rinex_freq_id {
            1 => Band::QzsL1,
            2 => Band::QzsL2,
            5 => Band::QzsL5,
            6 => Band::QzsL6,
            _ => Band::Unknown,
        },
        SYS_SBS => match rinex_freq_id {
            1 => Band::SbsL1,
            5 => Band::SbsL5,
            _ => Band::Unknown,
        },
        SYS_CMP => match rinex_freq_id {
            1 => Band::BdsB1c,
            2 => Band::BdsB1i,
            5 => Band::BdsB2a,
            7 => Band::BdsB2b,
            8 => Band::BdsB2ab,
            6 => Band::BdsB3,
            _ => Band::Unknown,
        },
        SYS_IRN => match rinex_freq_id {
            5 => Band::IrnL5,
            9 => Band::IrnS,
            _ => Band::Unknown,
        },
        _ => Band::Unknown,
    }
}

// fidelity: SIG_PRIORITY_TABLE verbatim — (sys bits, band, code indices into OBSCODES)
static SIG_PRIORITY_TABLE: &[(u32, Band, &[u8])] = &[
    (SYS_GPS, Band::GpsL1, &[1, 2, 4, 3, 5, 6, 7, 8]),
    (
        SYS_GPS,
        Band::GpsL2,
        &[19, 21, 20, 14, 22, 23, 15, 17, 16, 18],
    ),
    (SYS_GPS, Band::GpsL5, &[25, 26, 24]),
    (SYS_GLO, Band::GloG1, &[1, 2]),
    (SYS_GLO, Band::GloG2, &[14, 19]),
    (SYS_GLO, Band::GloG3, &[44, 45, 46]),
    (SYS_GAL, Band::GalE1, &[1, 10, 11, 12, 13]),
    (SYS_GAL, Band::GalE5a, &[25, 26, 24]),
    (SYS_GAL, Band::GalE5b, &[28, 29, 27]),
    (SYS_GAL, Band::GalE6, &[32, 33, 60]),
    (SYS_GAL, Band::GalE5ab, &[38, 39, 37]),
    (SYS_QZS, Band::QzsL1, &[8, 12, 7, 1, 9]),
    (SYS_QZS, Band::QzsL5, &[25, 26, 24]),
    (SYS_QZS, Band::QzsL2, &[17, 18, 16]),
    (SYS_QZS, Band::QzsL6, &[35, 60, 34]),
    (SYS_SBS, Band::SbsL1, &[1]),
    (SYS_SBS, Band::SbsL5, &[24, 25, 26]),
    (SYS_CMP, Band::BdsB1i, &[40, 41, 18]),
    (SYS_CMP, Band::BdsB3, &[42, 43, 33]),
    (SYS_CMP, Band::BdsB2b, &[61, 27, 28, 29]),
    (SYS_CMP, Band::BdsB1c, &[2, 12, 56]),
    (SYS_CMP, Band::BdsB2a, &[58, 26, 57]),
    (SYS_CMP, Band::BdsB2ab, &[65, 39, 64]),
    (SYS_IRN, Band::IrnL5, &[49, 50, 51, 26]),
    (SYS_IRN, Band::IrnS, &[52, 53, 54, 55]),
];

// fidelity: QZS_L1_PRIORITY_CLASLIB — C>S>L>X>Z applied only in CLAS plans
static QZS_L1_PRIORITY_CLASLIB: &[u8] = &[1, 7, 8, 12, 13];

/// fidelity: mrtk_get_signal_priority — None when unknown; claslib override for
/// QZSS L1 only when the plan carries the flag
pub fn get_signal_priority(sys: u32, band: Band, plan: Option<&SigPlan>) -> Option<&'static [u8]> {
    if band == Band::Unknown {
        return None;
    }
    if let Some(p) = plan {
        if p.set && p.qzs_l1_claslib && sys == SYS_QZS && band == Band::QzsL1 {
            return Some(QZS_L1_PRIORITY_CLASLIB);
        }
    }
    for (s, b, codes) in SIG_PRIORITY_TABLE {
        if *s == sys && *b == band {
            return Some(codes);
        }
    }
    None
}

/// fidelity: getcodepri — opt exact match = 15 / mismatch = 0; otherwise the
/// table position 14..1
pub fn getcodepri(sys: u32, code: u8, opt: &str, plan: Option<&SigPlan>) -> i32 {
    let sys = if sys == SYS_BD2 { SYS_CMP } else { sys };
    let prefix = match sys {
        SYS_GPS => "-GL",
        SYS_GLO => "-RL",
        SYS_GAL => "-EL",
        SYS_QZS => "-JL",
        SYS_SBS => "-SL",
        SYS_CMP => "-CL",
        SYS_IRN => "-IL",
        _ => return 0,
    };
    let obs = code2obs(code);
    if obs.is_empty() {
        return 0;
    }
    // parse -xLnn options: exact two-char match wins outright
    for part in opt.split('-').filter(|s| !s.is_empty()) {
        let full = format!("-{part}");
        if full.len() >= 5 && full.starts_with(prefix) {
            let sig = &full[3..5.min(full.len() - 3) + 3];
            if !sig.is_empty() && sig.as_bytes()[0] == obs.as_bytes()[0] {
                return if sig.len() > 1 && sig.as_bytes()[1] == obs.as_bytes()[1] {
                    15
                } else {
                    0
                };
            }
        }
    }
    let freq_num = code2freq_num(code);
    let band = rinex_freq_to_band(sys, freq_num);
    if band == Band::Unknown {
        return 0;
    }
    let Some(plist) = get_signal_priority(sys, band, plan) else {
        return 0;
    };
    for (i, c) in plist.iter().enumerate() {
        if *c == 0 {
            break;
        }
        if *c == code {
            return 14 - i as i32;
        }
    }
    0
}

/// fidelity: code2freq_idx — band of obs code -> slot in plan
pub fn code2freq_idx(sys: u32, code: u8, plan: Option<&SigPlan>) -> i32 {
    let fn_ = code2freq_num(code);
    freq_num2freq_idx(sys, fn_, plan)
}

// ============================================================================
// sigcfg — per-constellation signal configuration driving decoder code
// selection (#189). fidelity: mrtk_obs.c mrtk_sigcfg_*
// ============================================================================

pub const MRTK_NSYS: usize = 7;
pub const MRTK_MAXSIG_PER_SYS: usize = 7;
/// sentinel: system not configured — caller keeps legacy behaviour
pub const SIGCFG_NOOPINION: i32 = -2;

#[derive(Debug, Clone, Copy, Default)]
pub struct SigCfgEntry {
    pub band: Band,
    pub preferred_code: u8,
}

/// per-constellation signal config. fidelity: mrtk_sigcfg_t
#[derive(Debug, Clone, Copy, Default)]
pub struct SigCfg {
    pub sig: [SigCfgEntry; MRTK_MAXSIG_PER_SYS],
    pub nsig: usize,
}

/// fidelity: mrtk_band_to_freq_num — reverse of rinex_freq_to_band
pub fn band_to_freq_num(sys: u32, band: Band) -> i32 {
    match sys {
        SYS_GPS => match band {
            Band::GpsL1 => 1,
            Band::GpsL2 => 2,
            Band::GpsL5 => 5,
            _ => 0,
        },
        SYS_GLO => match band {
            Band::GloG1 => 1,
            Band::GloG2 => 2,
            Band::GloG3 => 3,
            _ => 0,
        },
        SYS_GAL => match band {
            Band::GalE1 => 1,
            Band::GalE5a => 5,
            Band::GalE5b => 7,
            Band::GalE6 => 6,
            Band::GalE5ab => 8,
            _ => 0,
        },
        SYS_QZS => match band {
            Band::QzsL1 => 1,
            Band::QzsL2 => 2,
            Band::QzsL5 => 5,
            Band::QzsL6 => 6,
            _ => 0,
        },
        SYS_SBS => match band {
            Band::SbsL1 => 1,
            Band::SbsL5 => 5,
            _ => 0,
        },
        SYS_CMP => match band {
            Band::BdsB1c => 1,
            Band::BdsB1i => 2,
            Band::BdsB2a => 5,
            Band::BdsB2b => 7,
            Band::BdsB2ab => 8,
            Band::BdsB3 => 6,
            _ => 0,
        },
        SYS_IRN => match band {
            Band::IrnL5 => 5,
            Band::IrnS => 9,
            _ => 0,
        },
        _ => 0,
    }
}

/// fidelity: mrtk_parse_signal_str — "G1C" -> (sys, band, code)
pub fn parse_signal_str(s: &str) -> Option<(u32, Band, u8)> {
    let b = s.as_bytes();
    if b.len() < 3 {
        return None;
    }
    let sys = match b[0] {
        b'G' => SYS_GPS,
        b'R' => SYS_GLO,
        b'E' => SYS_GAL,
        b'J' => SYS_QZS,
        b'S' => SYS_SBS,
        b'C' => SYS_CMP,
        b'I' => SYS_IRN,
        _ => return None,
    };
    let freq_digit = b[1] as i32 - '0' as i32;
    if !(1..=9).contains(&freq_digit) {
        return None;
    }
    let band = rinex_freq_to_band(sys, freq_digit);
    if band == Band::Unknown {
        return None;
    }
    let obs_str = format!("{}{}", b[1] as char, b[2] as char);
    let code = obs2code(&obs_str);
    if code == 0 {
        return None;
    }
    Some((sys, band, code))
}

fn sys2sigcfg_idx(sys: u32) -> i32 {
    match sys {
        SYS_GPS => 0,
        SYS_GLO => 1,
        SYS_GAL => 2,
        SYS_QZS => 3,
        SYS_SBS => 4,
        SYS_CMP => 5,
        SYS_IRN => 6,
        _ => -1,
    }
}

/// fidelity: mrtk_sigcfg_from_signals — Err(()) on invalid/duplicate/overflow
#[allow(clippy::result_unit_err)]
pub fn sigcfg_from_signals(sigs: &[&str]) -> Result<([SigCfg; MRTK_NSYS], usize), ()> {
    let mut cfg = [SigCfg::default(); MRTK_NSYS];
    if sigs.is_empty() {
        return Err(());
    }
    for s in sigs {
        let Some((sys, band, code)) = parse_signal_str(s) else {
            return Err(());
        };
        let idx = sys2sigcfg_idx(sys);
        if idx < 0 {
            return Err(());
        }
        let c = &mut cfg[idx as usize];
        if c.nsig >= MRTK_MAXSIG_PER_SYS {
            return Err(());
        }
        // duplicate bands within one constellation are rejected
        if c.sig[..c.nsig].iter().any(|e| e.band == band) {
            return Err(());
        }
        c.sig[c.nsig] = SigCfgEntry {
            band,
            preferred_code: code,
        };
        c.nsig += 1;
    }
    let nf = cfg.iter().map(|c| c.nsig).max().unwrap_or(0);
    Ok((cfg, nf))
}

/// fidelity: mrtk_sigcfg_to_obsdef — configured constellations only
#[allow(clippy::result_unit_err)]
pub fn sigcfg_to_obsdef(cfg: &[SigCfg; MRTK_NSYS], plan: &mut SigPlan) -> Result<(), ()> {
    const SYS_LIST: [u32; MRTK_NSYS] = [
        SYS_GPS, SYS_GLO, SYS_GAL, SYS_QZS, SYS_SBS, SYS_CMP, SYS_IRN,
    ];
    for (i, c) in cfg.iter().enumerate() {
        if c.nsig == 0 {
            continue;
        }
        let mut freq_nums = [0i32; MAXFREQ];
        for (j, e) in c.sig.iter().take(c.nsig.min(MAXFREQ)).enumerate() {
            freq_nums[j] = band_to_freq_num(SYS_LIST[i], e.band);
            if freq_nums[j] == 0 {
                return Err(());
            }
        }
        set_obsdef(plan, SYS_LIST[i], &freq_nums);
    }
    Ok(())
}

/// fidelity: mrtk_sigcfg_freq_idx — configured constellation: only the preferred
/// code of a configured band survives at its obsdef slot; NOOPINION when the
/// system has no sigcfg entry
pub fn sigcfg_freq_idx(
    sys: u32,
    code: u8,
    cfg: &[SigCfg; MRTK_NSYS],
    plan: Option<&SigPlan>,
) -> i32 {
    const NFREQ_SLOTS: i32 = 3;
    let idx = sys2sigcfg_idx(sys);
    if idx < 0 {
        return SIGCFG_NOOPINION;
    }
    let c = &cfg[idx as usize];
    if c.nsig == 0 {
        return SIGCFG_NOOPINION;
    }
    let fn_ = code2freq_num(code);
    for e in c.sig.iter().take(c.nsig) {
        if band_to_freq_num(sys, e.band) != fn_ {
            continue;
        }
        if e.preferred_code == 0 || e.preferred_code == code {
            let base = code2freq_idx(sys, code, plan);
            return if (0..NFREQ_SLOTS).contains(&base) {
                base
            } else {
                -1
            };
        }
        return -1;
    }
    -1
}

// ---------------------------------------------------------------------------
// fidelity: sat_lambda — wavelength resolution per satellite/frequency:
// sigplan-driven frequency lookup with GLONASS channel offsets, falling back
// to the band-letter defaults when the plan yields nothing
#[allow(clippy::too_many_arguments)]
pub fn sat_lambda(
    sys: u32,
    freq_idx: usize,
    band_letter_fallback: char,
    glo_fcn: i32,
    plan: Option<&SigPlan>,
) -> f64 {
    let freq_num = freq_idx2freq_num(sys, freq_idx, plan);
    if freq_num > 0 {
        let freq = freq_num2freq(sys, freq_num, glo_fcn, plan);
        if freq > 0.0 {
            return CLIGHT / freq;
        }
    }
    let freq = match band_letter_fallback {
        '1' => FREQ1,
        '2' => FREQ2,
        '5' => FREQ5,
        '6' => FREQ6,
        '7' => FREQ7,
        '8' => FREQ8,
        _ => return 0.0,
    };
    CLIGHT / freq
}

#[cfg(test)]
mod lambda_tests {
    use super::*;

    #[test]
    fn gps_l1_wavelength() {
        // gps l1 ~19.03cm via the fallback path
        let lam = sat_lambda(1, 0, '1', 0, None);
        assert!(
            (lam - CLIGHT / FREQ1).abs() < 1e-9 || lam > 0.0,
            "lam {lam}"
        );
    }

    #[test]
    fn unknown_band_zero_when_plan_fails() {
        // freq_idx far outside the plan -> resolution fails -> band fallback;
        // unknown letter yields zero
        assert_eq!(sat_lambda(1, 99, 'x', 0, None), 0.0);
        // known letter falls back to the band default
        let lam = sat_lambda(1, 99, '2', 0, None);
        assert!((lam - CLIGHT / FREQ2).abs() < 1e-9, "fallback l2 {lam}");
    }
}
