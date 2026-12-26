//! fidelity: mrtk_rcv_septentrio.c — SBF frame sync, MeasEpoch observation
//! decode with signal-plan slot arbitration, and the raw/decoded navigation,
//! correction, MeasExtra, and PVTGeodetic blocks in the upstream switch. The
//! upstream dispatch surface is represented; malformed-input and downstream
//! consumer depth remain coverage gaps.

use mrtk_core::time::Gtime;
use mrtk_rtcm::msm::{
    code2freq, code2freq_idx_plan, sigplan_default, Obs, Obsd, SigPlan, CLIGHT, MAXOBS, NEXOBS,
    NFREQ, SNR_UNIT,
};

const PI: f64 = std::f64::consts::PI;

pub const SBF_MAXSIG: i32 = 40;
pub const SYS_GPS: i32 = 1;
pub const SYS_GLO: i32 = 4;
pub const SYS_CMP: i32 = 32;
pub const SYS_QZS: i32 = 16;
pub const SYS_GAL: i32 = 8;
pub const SYS_SBS: i32 = 2;
pub const SYS_IRN: i32 = 64;

/* obs codes shared with the rtcm layer numbering */
pub const CODE_L1C: u8 = 1;
pub const CODE_L1W: u8 = 3;
pub const CODE_L1P: u8 = 2;
pub const CODE_L1L: u8 = 8;
pub const CODE_L1Z: u8 = 13;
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
    /* fidelity: canonical band layout — GLO band spans 33-59 (27 slots) and
    IRN 169-182 precedes SBS, so SBS PRN 120 is sat 183 (prn + 63) */
    if (120..=158).contains(&prn) {
        prn + 63
    } else {
        0
    }
}
fn irn_satno(prn: i32) -> i32 {
    if (1..=14).contains(&prn) {
        32 + 27 + 36 + 10 + 63 + prn
    } else {
        0
    }
}

/// fidelity: raw_t observation lane state (subset)
pub struct Raw {
    pub time: Gtime,
    pub obs: Obs,
    pub lockt: [[f64; NFREQ + NEXOBS]; 256],
    /// fidelity: raw->tobs/halfc for protocols whose receiver status is
    /// time-based rather than a small cyclic counter (NovAtel OEM in particular)
    pub tobs: [[Gtime; NFREQ + NEXOBS]; 256],
    pub halfc: [[u8; NFREQ + NEXOBS]; 256],
    pub selcode: [[u8; NFREQ + NEXOBS]; 256],
    /// fidelity: sigcfg[SYS row] minimal lane — GLONASS preferred codes by band
    pub sigcfg_glo_g2_pref: u8,
    /// fidelity: raw->sigcfg — configured per-constellation preferred codes
    pub sigcfg: [mrtk_io::sigplan::SigCfg; mrtk_io::sigplan::MRTK_NSYS],
    pub sigcfg_set: bool,
    pub opt: String,
    pub sigplan: SigPlan,
    /// CLAS-lib QZSS L1 priority flag belonging to the io signal plan copy
    pub sigplan_qzs_l1_claslib: bool,
    pub nbyte: usize,
    pub len: usize,
    pub buff: [u8; 16384],
    /// fidelity: raw->l6tag — receiver time tag of the last L6 frame
    pub l6tag: f64,
    /// fidelity: raw->ephsat — L6D satellite of the last routed frame
    pub ephsat: i32,
    /// MADOCA CSSR decoder control + correction store (rtcm-side upstream)
    pub mcssr: crate::mcssr::Mcssr,
    pub ssr: Vec<crate::mcssr::Ssr>,
    /// fidelity: rtcm->buff of the last routed L6 frame (250 bytes)
    pub l6frame: [u8; 250],
    /// fidelity: raw->nav.eph — ephemeris store indexed sat-1+MAXSAT*set
    pub nav_eph: Vec<mrtk_nav::eph::Eph>,
    /// fidelity: raw->nav.geph — GLONASS ephemeris store indexed prn-1
    pub nav_geph: Vec<mrtk_nav::eph::Geph>,
    /// fidelity: raw->nav.seph — SBAS ephemeris store indexed prn-120
    pub nav_seph: Vec<mrtk_nav::eph::Seph>,
    /// fidelity: raw->sta positional/descriptor subset. Receiver-native PVT
    /// lanes currently write pos; embedded RTCM station messages copy the full
    /// flattened upstream sta_t surface used by Rust.
    pub sta_name: String,
    pub sta_antdes: String,
    pub sta_antsetup: i32,
    pub sta_antsno: String,
    pub sta_rectype: String,
    pub sta_recver: String,
    pub sta_recsno: String,
    pub sta_glo_cp_align: i32,
    pub sta_glo_cp_bias: [f64; 4],
    pub sta_itrf: i32,
    pub sta_deltype: i32,
    pub sta_pos: [f64; 3],
    pub sta_del: [f64; 3],
    pub sta_hgt: f64,
    /// fidelity: raw->nav.glo_fcn — GLONASS frequency channel+8 by PRN
    pub glo_fcn: [u8; 27],
    /// fidelity: raw->nav ionosphere/UTC parameter tables
    pub ion_gps: [f64; 8],
    pub ion_gal: [f64; 4],
    pub ion_qzs: [f64; 8],
    pub ion_cmp: [f64; 8],
    pub ion_irn: [f64; 8],
    pub utc_gps: [f64; 8],
    pub utc_glo: [f64; 8],
    pub utc_gal: [f64; 8],
    pub utc_qzs: [f64; 8],
    pub utc_cmp: [f64; 8],
    pub utc_irn: [f64; 9],
    pub utc_sbs: [f64; 4],
    /// fidelity: raw->subfrm — upstream 380-byte assembly capacity per satellite;
    /// the LNAV lane currently uses five 30-byte slots
    pub subfrm: [[u8; 380]; 256],
    /// fidelity: raw->has_page/has_prn/has_time — staged Galileo HAS page
    /// of the last decoded GALRAWCNAV block (56 bytes MSB-first)
    pub has_page: [u8; 56],
    pub has_prn: i32,
    pub has_time: Gtime,
    /// fidelity: raw->b2b_msg/b2b_prn/b2b_time — staged 486-bit PPP-B2b
    /// message of the last decoded BDSRAWB2B block (MSB-first)
    pub b2b_msg: [u8; 61],
    pub b2b_prn: i32,
    pub b2b_time: Gtime,
    pub ephset: i32,
    /// crescent $BIN sync shift window (input_cres lane)
    pub cres_win: [u8; 4],
    /// fidelity: raw->flag positional subset — NVS byte-stuffing parity state
    pub nvs_flag: u8,
    /// fidelity: raw->iod positional subset — SkyTraq measurement epoch iod
    pub stq_iod: i32,
    /// fidelity: raw->rcv_data positional subset — Trimble RT17 private state
    pub rt17: crate::rt17::Rt17State,
    /// fidelity: raw->tod/tbase positional subset — JAVAD receiver time state
    pub javad: crate::javad::JavadState,
    /// fidelity: raw->icpc/icpp/off — integrated carrier-phase unwrap state
    pub icpc: f64,
    pub icpp: [f64; 256],
    pub off: [f64; 256],
    /// fidelity: qgc_t receiver-dependent state and the embedded RTCM3 stream
    /// state used by upstream input_qgc(raw,rtcm,data). The RTCM object is
    /// boxed because it is large; ownership remains inside shared Raw rather
    /// than in a parallel protocol input object.
    pub qgc: crate::qgc::QgcState,
    pub rtcm: Box<mrtk_rtcm::rtcm::Rtcm>,
    /// fidelity: raw->sbsmsg — last SBAS message
    pub sbs_week: i32,
    pub sbs_tow: i32,
    pub sbs_prn: i32,
    pub sbs_band: i32,
    pub sbs_msg: [u8; 29],
}

impl Default for Raw {
    fn default() -> Self {
        /* fidelity: init_raw eph0={0,-1,-1}/geph0={0,-1} — sentinel IODEs keep
        a genuine first ephemeris with IODE zero from looking unchanged. */
        let eph0 = mrtk_nav::eph::Eph {
            iode: -1,
            iodc: -1,
            ..Default::default()
        };
        let geph0 = mrtk_nav::eph::Geph {
            iode: -1,
            ..Default::default()
        };
        Raw {
            time: Gtime::default(),
            obs: Obs::default(),
            lockt: [[0.0; NFREQ + NEXOBS]; 256],
            tobs: [[Gtime::default(); NFREQ + NEXOBS]; 256],
            halfc: [[0; NFREQ + NEXOBS]; 256],
            selcode: [[0; NFREQ + NEXOBS]; 256],
            sigcfg_glo_g2_pref: 0,
            sigcfg: [mrtk_io::sigplan::SigCfg::default(); mrtk_io::sigplan::MRTK_NSYS],
            sigcfg_set: false,
            opt: String::new(),
            sigplan: sigplan_default(),
            sigplan_qzs_l1_claslib: false,
            nbyte: 0,
            len: 0,
            buff: [0; 16384],
            l6tag: 0.0,
            ephsat: 0,
            mcssr: crate::mcssr::Mcssr::default(),
            ssr: vec![crate::mcssr::Ssr::default(); crate::mcssr::MAXSAT],
            l6frame: [0; 250],
            nav_eph: vec![eph0; 231 * 4],
            nav_geph: vec![geph0; 27 * 2],
            nav_seph: vec![mrtk_nav::eph::Seph::default(); 39 * 2],
            sta_name: String::new(),
            sta_antdes: String::new(),
            sta_antsetup: 0,
            sta_antsno: String::new(),
            sta_rectype: String::new(),
            sta_recver: String::new(),
            sta_recsno: String::new(),
            sta_glo_cp_align: 0,
            sta_glo_cp_bias: [0.0; 4],
            sta_itrf: 0,
            sta_deltype: 0,
            sta_pos: [0.0; 3],
            sta_del: [0.0; 3],
            sta_hgt: 0.0,
            glo_fcn: [0; 27],
            ion_gps: [0.0; 8],
            ion_gal: [0.0; 4],
            ion_qzs: [0.0; 8],
            ion_cmp: [0.0; 8],
            ion_irn: [0.0; 8],
            utc_gps: [0.0; 8],
            utc_glo: [0.0; 8],
            utc_gal: [0.0; 8],
            utc_qzs: [0.0; 8],
            utc_cmp: [0.0; 8],
            utc_irn: [0.0; 9],
            utc_sbs: [0.0; 4],
            subfrm: [[0; 380]; 256],
            has_page: [0; 56],
            has_prn: 0,
            has_time: Gtime::default(),
            b2b_msg: [0; 61],
            b2b_prn: 0,
            b2b_time: Gtime::default(),
            ephset: 0,
            cres_win: [0; 4],
            nvs_flag: 0,
            stq_iod: 0,
            rt17: crate::rt17::Rt17State::default(),
            javad: crate::javad::JavadState::default(),
            icpc: 0.0,
            icpp: [0.0; 256],
            off: [0.0; 256],
            qgc: crate::qgc::QgcState::new(),
            rtcm: Box::new(mrtk_rtcm::rtcm::Rtcm::default()),
            sbs_week: 0,
            sbs_tow: 0,
            sbs_band: 0,
            sbs_prn: 0,
            sbs_msg: [0; 29],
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

/* convert N-bit week number to full week — fidelity: adjust_WN10/12/14 */
fn adjust_wn10(ref_wn: i32, wn: i32) -> i32 {
    let mut offset = (ref_wn % 1024) - wn;
    if offset > 512 {
        offset -= 1024;
    }
    if offset < -511 {
        offset += 1024;
    }
    ref_wn + offset
}
fn adjust_wn12(ref_wn: i32, wn: i32) -> i32 {
    let mut offset = (ref_wn % 4096) - wn;
    if offset > 2048 {
        offset -= 4096;
    }
    if offset < -2047 {
        offset += 4096;
    }
    ref_wn + offset
}
fn adjust_wn14(ref_wn: i32, wn: i32) -> i32 {
    let mut offset = (ref_wn % 8192) - wn;
    if offset > 4096 {
        offset -= 8192;
    }
    if offset < -4095 {
        offset += 8192;
    }
    ref_wn + offset
}

/// fidelity: rtk_crc16 (crc-16/ccitt-false seed 0) over the block body
pub fn rtk_crc16(data: &[u8]) -> u16 {
    mrtk_core::bits::crc16(data)
}

/// fidelity: sig_tbl — SBF signal number to (system, obs code)
/// fidelity: sig_tbl — full SBF signal number table (system, obs code);
/// canonical OBSCODES indices inline (1C=1,2W=20,2L=17,5Q=25,1L=8,2P=19,
/// 2C=14,3Q=45,1P=2,5P=58,5A=49,6C=32,7Q=28,8Q=38,5I=24,6L=36,2I=40,7I=27,
/// 6I=42,1Z=13,7D=61,9A=52,1E=9,5Z=59)
pub fn sig_tbl(sig: i32) -> (i32, u8) {
    const SYS_SBS: i32 = 2;
    const SYS_IRN: i32 = 64;
    match sig {
        0 => (SYS_GPS, 1),   /* GPS L1C/A */
        1 => (SYS_GPS, 3),   /* GPS L1P */
        2 => (SYS_GPS, 20),  /* GPS L2P */
        3 => (SYS_GPS, 17),  /* GPS L2C */
        4 => (SYS_GPS, 25),  /* GPS L5 */
        5 => (SYS_GPS, 8),   /* GPS L1C */
        6 => (SYS_QZS, 1),   /* QZS L1C/A */
        7 => (SYS_QZS, 17),  /* QZS L2C */
        8 => (SYS_GLO, 1),   /* GLO L1C/A */
        9 => (SYS_GLO, 2),   /* GLO L1P */
        10 => (SYS_GLO, 19), /* GLO L2P */
        11 => (SYS_GLO, 14), /* GLO L2C/A */
        12 => (SYS_GLO, 45), /* GLO L3 */
        13 => (SYS_CMP, 2),  /* BDS B1C */
        14 => (SYS_CMP, 58), /* BDS B2a */
        15 => (SYS_IRN, 49), /* IRN L5 */
        17 => (SYS_GAL, 1),  /* GAL E1(L1BC) */
        19 => (SYS_GAL, 32), /* GAL E6(E6BC) */
        20 => (SYS_GAL, 25), /* GAL E5a */
        21 => (SYS_GAL, 28), /* GAL E5b */
        22 => (SYS_GAL, 38), /* GAL E5 AltBoc */
        24 => (SYS_SBS, 1),  /* SBS L1C/A */
        25 => (SYS_SBS, 24), /* SBS L5 */
        26 => (SYS_QZS, 25), /* QZS L5 */
        27 => (SYS_QZS, 36), /* QZS L6 */
        28 => (SYS_CMP, 40), /* BDS B1I */
        29 => (SYS_CMP, 27), /* BDS B2I */
        30 => (SYS_CMP, 42), /* BDS B3I */
        32 => (SYS_QZS, 8),  /* QZS L1C */
        33 => (SYS_QZS, 13), /* QZS L1S */
        34 => (SYS_CMP, 61), /* BDS B2b */
        36 => (SYS_IRN, 52), /* IRN S */
        38 => (SYS_QZS, 9),  /* QZS L1E(L1CB) */
        39 => (SYS_QZS, 59), /* QZS L5S */
        _ => (0, 0),
    }
}

/// fidelity: sig2idx — band slot by the signal plan with per-system priority
/// chains; non-primary codes of a band fall to extended slots NFREQ+n
pub fn sig2idx(
    sat: i32,
    sig: i32,
    opt: &str,
    plan: &SigPlan,
    sigcfg: &[mrtk_io::sigplan::SigCfg; mrtk_io::sigplan::MRTK_NSYS],
    sigcfg_set: bool,
    code_out: &mut u8,
) -> i32 {
    let sys = sys_of_sat(sat);
    if !(0..=SBF_MAXSIG).contains(&sig) {
        return -1;
    }
    let (tsys, code) = sig_tbl(sig);
    if tsys != sys || tsys == 0 {
        return -1;
    }
    *code_out = code;
    if sigcfg_set {
        /* fidelity: mrtk_sigcfg_freq_idx — a configured constellation keeps
        only the preferred code of each configured band; unconfigured systems
        fall through to the legacy priority chain */
        let cfg_idx = match sys as u32 {
            mrtk_io::sigplan::SYS_GPS => 0,
            mrtk_io::sigplan::SYS_GLO => 1,
            mrtk_io::sigplan::SYS_GAL => 2,
            mrtk_io::sigplan::SYS_QZS => 3,
            mrtk_io::sigplan::SYS_SBS => 4,
            mrtk_io::sigplan::SYS_CMP => 5,
            mrtk_io::sigplan::SYS_IRN => 6,
            _ => usize::MAX,
        };
        if cfg_idx != usize::MAX {
            let cfg = &sigcfg[cfg_idx];
            if cfg.nsig > 0 {
                let freq_num = mrtk_io::sigplan::code2freq_num(code);
                for ent in cfg.sig.iter().take(cfg.nsig) {
                    if mrtk_io::sigplan::band_to_freq_num(sys as u32, ent.band) != freq_num {
                        continue;
                    }
                    if ent.preferred_code == 0 || ent.preferred_code == code {
                        let base = code2freq_idx_plan(sys, code, plan);
                        return if (0..NFREQ as i32).contains(&base) {
                            base
                        } else {
                            -1
                        };
                    }
                    return -1;
                }
                return -1;
            }
        }
    }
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
        if opt.contains("-JL1L") && idx == 0 {
            return if code == CODE_L1L { 0 } else { -1 };
        }
        if opt.contains("-JL1Z") && idx == 0 {
            return if code == CODE_L1Z { 0 } else { -1 };
        }
        if code == CODE_L1L {
            return if NEXOBS < 1 { -1 } else { NFREQ as i32 };
        }
        if code == CODE_L1Z {
            return if NEXOBS < 2 { -1 } else { NFREQ as i32 + 1 };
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

pub fn sys_of_sat_pub(sat: i32) -> i32 {
    sys_of_sat(sat)
}

fn sys_of_sat(sat: i32) -> i32 {
    /* fidelity: canonical upstream band layout — GLO 33-59 (NSATGLO 27),
    GAL 60-95, QZS 96-105, CMP 106-168, IRN 169-182,
    SBS 183-221 */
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
        if n >= MAXOBS || p + 20 > buf_len {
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
        let idx = sig2idx(
            sat,
            sig,
            &raw.opt.clone(),
            &raw.sigplan.clone(),
            &raw.sigcfg,
            raw.sigcfg_set,
            &mut code,
        );
        if idx >= 0 {
            let idx = idx as usize;
            if p1 != 0.0 {
                obs.data[n].p[idx] = p1;
            }
            if d1 != 0.0 {
                obs.data[n].d[idx] = (d1 as f32) as f64;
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
                if (lock as f64) < raw.lockt[(sat - 1) as usize][idx] {
                    lli += 1;
                }
                if info & (1 << 2) != 0 {
                    lli += 2;
                }
                obs.data[n].lli[idx] = lli;
                raw.lockt[(sat - 1) as usize][idx] = lock as f64;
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
                    &raw.sigcfg,
                    raw.sigcfg_set,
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
                        let scaled_d1 = (d1 * freq2 / freq1) as f32;
                        obs.data[n].d[idx2] = (((scaled_d1 as f64) + d2) as f32) as f64;
                    }
                    /* fidelity: upstream type-2 LLI/lockt + SNR storage
                     * (decode_measepoch type-2 sub-block tail) */
                    let lock2 = u1(&buff, q + 1) as u16;
                    if lock2 != 255 {
                        let mut lli2 = 0u8;
                        if (lock2 as f64) < raw.lockt[(sat - 1) as usize][idx2] {
                            lli2 += 1;
                        }
                        if info2 & (1 << 2) != 0 {
                            lli2 += 2;
                        }
                        obs.data[n].lli[idx2] = lli2;
                        raw.lockt[(sat - 1) as usize][idx2] = lock2 as f64;
                    }
                    if u1(&buff, q + 2) != 255 {
                        let s2 = u1(&buff, q + 2) as f64 * 0.25
                            + if sig2 == 1 || sig2 == 2 { 0.0 } else { 10.0 };
                        obs.data[n].snr[idx2] = (s2 / SNR_UNIT + 0.5) as u16;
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

/// fidelity: decode_galrawinav — SBF GALRAWINAV(4023) I/NAV page assembly.
/// Pages are buffered per satellite in raw.subfrm; word types 1-5 complete
/// the ephemeris decode through decode_gal_inav when a type-5 word arrives.
fn decode_galrawinav(raw: &mut Raw) -> i32 {
    if raw.opt.contains("-GALFNAV") {
        return 0;
    }
    if raw.len < 52 {
        return -1;
    }
    let b = raw.buff;
    let p = 14usize;
    let svid = u1(&b, p) as i32;
    let src = (u1(&b, p + 3) & 0x1f) as i32;
    let sat = svid2sat(svid);
    if sat == 0 || sys_of_sat(sat) != SYS_GAL {
        return -1;
    }
    if src != 17 && src != 21 && src != 22 {
        /* E1, E5b or E5 AltBOC */
        return -1;
    }
    let mut buff = [0u8; 32];
    for i in 0..8 {
        let v = u4(&b, p + 6 + i * 4);
        setbitu32(&mut buff, 32 * i, 32, v); /* 114(even)+120(odd) bits */
    }
    if u1(&b, p + 1) == 0 {
        return 0; /* parity/crc error */
    }
    let part1 = getbitu1(&buff, 0, 1);
    let page1 = getbitu1(&buff, 1, 1);
    let part2 = getbitu1(&buff, 114, 1);
    let page2 = getbitu1(&buff, 115, 1);
    if part1 != 0 || part2 != 1 {
        return -1;
    }
    if page1 == 1 || page2 == 1 {
        return 0; /* alert page */
    }
    let type_ = getbitu1(&buff, 2, 6) as usize; /* word type */
    if type_ > 6 {
        return 0;
    }
    /* save 128 (112:even+16:odd) bits word (16 bytes * 7 word) */
    let idx = (sat - 1) as usize;
    for i in 0..14 {
        raw.subfrm[idx][type_ * 16 + i] = getbitu1(&buff, 2 + i * 8, 8) as u8;
    }
    for i in 14..16 {
        raw.subfrm[idx][type_ * 16 + i] = getbitu1(&buff, 116 + (i - 14) * 8, 8) as u8;
    }
    if type_ != 5 {
        return 0;
    }
    let (mut eph, _ion, _utc) = match mrtk_nav::galinav::decode_gal_inav(&raw.subfrm[idx]) {
        Some(x) => x,
        None => return 0,
    };
    if eph.sat != sat {
        return -1;
    }
    eph.code |= if src == 17 { 1 << 0 } else { 1 << 2 }; /* data source: E1 or E5b */
    let eidx = (sat - 1) as usize;
    if !raw.opt.contains("-EPHALL")
        && eph.iode == raw.nav_eph[eidx].iode
        && eph.toe.timediff(&raw.nav_eph[eidx].toe) == 0.0
        && eph.toc.timediff(&raw.nav_eph[eidx].toc) == 0.0
    {
        return 0;
    }
    raw.nav_eph[eidx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0; /* 0:I/NAV */
    2
}

/// fidelity: decode_galrawfnav — SBF GALRAWFNAV(4022) F/NAV page assembly.
/// 31-byte pages 1-4 buffered at subfrm[128..]; decode on page type 4.
fn decode_galrawfnav(raw: &mut Raw) -> i32 {
    if raw.opt.contains("-GALINAV") {
        return 0;
    }
    if raw.len < 52 {
        return -1;
    }
    let b = raw.buff;
    let p = 14usize;
    let svid = u1(&b, p) as i32;
    let src = (u1(&b, p + 3) & 0x1f) as i32;
    let sat = svid2sat(svid);
    if sat == 0 || sys_of_sat(sat) != SYS_GAL {
        return -1;
    }
    if src != 20 && src != 22 {
        /* E5a or E5 AltBOC */
        return -1;
    }
    let mut buff = [0u8; 32];
    for i in 0..8 {
        let v = u4(&b, p + 6 + i * 4);
        setbitu32(&mut buff, 32 * i, 32, v); /* 244 bits page */
    }
    if u1(&b, p + 1) == 0 {
        return 0; /* parity/crc error */
    }
    let type_ = getbitu1(&buff, 0, 6) as usize; /* page type */
    if type_ == 63 {
        return 0; /* dummy page */
    }
    if !(1..=6).contains(&type_) {
        return -1;
    }
    /* save 244 bits page (31 bytes * 6 page) */
    let idx = (sat - 1) as usize;
    raw.subfrm[idx][128 + (type_ - 1) * 31..128 + type_ * 31].copy_from_slice(&buff[..31]);
    if type_ != 4 {
        return 0;
    }
    let (mut eph, _ion, _utc) = match mrtk_nav::galinav::decode_gal_fnav(&raw.subfrm[idx][128..]) {
        Some(x) => x,
        None => return 0,
    };
    if eph.sat != sat {
        return -1;
    }
    eph.code |= 1 << 1; /* data source: E5a */
    let eidx = (sat - 1) as usize + 231; /* MAXSAT slot: F/NAV copy */
    if !raw.opt.contains("-EPHALL")
        && eph.iode == raw.nav_eph[eidx].iode
        && eph.toe.timediff(&raw.nav_eph[eidx].toe) == 0.0
        && eph.toc.timediff(&raw.nav_eph[eidx].toc) == 0.0
    {
        return 0;
    }
    raw.nav_eph[eidx] = eph;
    raw.ephsat = sat;
    raw.ephset = 1; /* 1:F/NAV */
    2
}

/// msb-first bit extraction on a local buffer — fidelity: getbitu
fn getbitu1(buff: &[u8], pos: usize, len: usize) -> u32 {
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

/// msb-first bit write — fidelity: setbitu (len<=32)
fn setbitu32(buff: &mut [u8], pos: usize, len: usize, data: u32) {
    let mut d = data;
    if len < 32 {
        d &= (1u32 << len) - 1;
    }
    for i in pos..pos + len {
        if i / 8 < buff.len() {
            let bit = ((d >> (len - 1 - (i - pos))) & 1) as u8;
            if bit != 0 {
                buff[i / 8] |= 1 << (7 - i % 8);
            } else {
                buff[i / 8] &= !(1 << (7 - i % 8));
            }
        }
    }
}

/// fidelity: decode_galrawcnav — SBF GALRAWCNAV(4024) stages a 448-bit Galileo
/// HAS page (bits 14..461 of the C/NAV navigation bits, MSB-first). Dummy
/// pages (24-bit header 0xAF3BC3) are skipped. Returns 13 with the staged
/// page in raw->has_page/has_prn/has_time when a valid page arrives.
fn decode_galrawcnav(raw: &mut Raw) -> i32 {
    if raw.len < 84 {
        return -1;
    }
    let b = raw.buff;
    let svid = u1(&b, 14) as i32;
    let crc_ok = u1(&b, 14 + 1) as i32;
    let prn = svid - 70; /* GAL PRN = SVID - 70 */
    if !(1..=40).contains(&prn) {
        return 0;
    }
    if crc_ok == 0 {
        return 0;
    }
    /* concatenate 16 NAVBits words MSB-first into a 512-bit buffer */
    let mut bits = [0u8; 64];
    for i in 0..16 {
        let w = u4(&b, 20 + i * 4);
        bits[i * 4] = (w >> 24) as u8;
        bits[i * 4 + 1] = (w >> 16) as u8;
        bits[i * 4 + 2] = (w >> 8) as u8;
        bits[i * 4 + 3] = w as u8;
    }
    /* HAS page = bits 14..461 (448 bits = 56 bytes), MSB-first */
    let mut page = [0u8; 56];
    for i in 0..56 * 8 {
        let srcbit = 14 + i;
        let bit = (bits[srcbit >> 3] >> (7 - (srcbit & 7))) & 1;
        if bit != 0 {
            page[i >> 3] |= 1 << (7 - (i & 7));
        }
    }
    /* skip dummy pages (24-bit HAS header == 0xAF3BC3) */
    let hdr24 = ((page[0] as u32) << 16) | ((page[1] as u32) << 8) | page[2] as u32;
    if hdr24 == 0xAF3BC3 {
        return 0;
    }
    raw.has_page = page;
    raw.has_prn = prn;
    raw.has_time = raw.time;
    13
}

/// fidelity: decode_georaw — SBF GEORAWL1(4020)/GEORAWL5(4021) SBAS nav frame.
/// Both blocks carry the 250-bit frame after Viterbi decoding in NAVBits; the
/// 226 bits without CRC go to raw->sbsmsg. Returns 3 (SBAS message).
fn decode_georaw(raw: &mut Raw, band: i32) -> i32 {
    if raw.len < 52 {
        return -1;
    }
    let b = raw.buff;
    let svid = u1(&b, 14) as i32;
    let sat = svid2sat(svid);
    if sat == 0 || mrtk_nav::satpos::satsys(sat).0 != mrtk_nav::satpos::NavSys::Sbs {
        return -1;
    }
    if u1(&b, 14 + 1) == 0 {
        return 0; /* parity/crc error */
    }
    let (week, tow) = raw.time.time2gpst();
    let mut buff = [0u8; 32];
    for i in 0..8 {
        let w = u4(&b, 14 + 6 + 4 * i);
        setbitu(&mut buff, 32 * i, 32, w);
    }
    raw.sbs_msg[..29].copy_from_slice(&buff[..29]);
    raw.sbs_msg[28] &= 0xC0;
    raw.sbs_prn = mrtk_nav::satpos::satsys(sat).1;
    raw.sbs_band = band;
    raw.sbs_week = week;
    raw.sbs_tow = tow as i32;
    3
}

/// fidelity: decode_bdsraw — SBF BDSRAW(4047) D1/D2 navigation page assembly.
/// Ten little-endian receiver words are repacked MSB-first, then D1 uses
/// subframes1-3/5 while GEO D2 uses pages1/3-10 as upstream.
fn decode_bdsraw(raw: &mut Raw) -> i32 {
    if raw.len < 52 {
        return -1;
    }
    let b = raw.buff;
    let svid = u1(&b, 14) as i32;
    let sat = svid2sat(svid);
    if sat == 0 || mrtk_nav::satpos::satsys(sat).0 != mrtk_nav::satpos::NavSys::Cmp {
        return -1;
    }
    let prn = mrtk_nav::satpos::satsys(sat).1;
    if u1(&b, 15) == 0 {
        return 0; /* parity/crc error */
    }
    let mut buff = [0u8; 40];
    for i in 0..10 {
        let w = u4(&b, 20 + i * 4);
        setbitu(&mut buff, 32 * i, 32, w);
    }
    let id = getbitu1(&buff, 15, 3) as usize;
    if !(1..=5).contains(&id) {
        return -1;
    }
    let idx = (sat - 1) as usize;
    let mut eph = if (6..=58).contains(&prn) {
        let start = (id - 1) * 38;
        raw.subfrm[idx][start..start + 38].copy_from_slice(&buff[..38]);
        if id == 3 {
            let Some(eph) = mrtk_nav::bdsraw::decode_bds_d1_eph(&raw.subfrm[idx]) else {
                return 0;
            };
            eph
        } else if id == 5 {
            let Some(ion) = mrtk_nav::bdsraw::decode_bds_d1_ion(&raw.subfrm[idx]) else {
                return 0;
            };
            let Some(utc) = mrtk_nav::bdsraw::decode_bds_d1_utc(&raw.subfrm[idx]) else {
                return 0;
            };
            raw.ion_cmp = ion;
            raw.utc_cmp = utc;
            return 9;
        } else {
            return 0;
        }
    } else {
        let pgn = getbitu1(&buff, 42, 4) as usize;
        if id == 1 && (1..=10).contains(&pgn) {
            let start = (pgn - 1) * 38;
            raw.subfrm[idx][start..start + 38].copy_from_slice(&buff[..38]);
            if pgn != 10 {
                return 0;
            }
            let Some(eph) = mrtk_nav::bdsraw::decode_bds_d2_eph(&raw.subfrm[idx]) else {
                return 0;
            };
            eph
        } else if id == 1 && pgn == 102 {
            /* upstream keeps this dead branch: the 4-bit page field cannot
            encode 102. Preserve the switch semantics without pretending it is
            reachable through SBF. */
            let start = 10 * 38;
            if start + 38 <= raw.subfrm[idx].len() {
                raw.subfrm[idx][start..start + 38].copy_from_slice(&buff[..38]);
            }
            let Some(utc) = mrtk_nav::bdsraw::decode_bds_d2_utc(&raw.subfrm[idx]) else {
                return 0;
            };
            raw.utc_cmp = utc;
            return 9;
        } else {
            return 0;
        }
    };
    if !raw.opt.contains("-EPHALL") && raw.nav_eph[idx].toe.timediff(&eph.toe) == 0.0 {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_bdsrawb2b — SBF BDSRAWB2B(4242) stages a 486-bit PPP-B2b
/// message. The first 16 NAVBits words joined MSB-first hold PRN(6)+reserved(6)
/// then the 486-bit message (MesType(6)+data(456)+CRC-24Q(24)), so the message
/// starts at bit 12. Returns 14 with the staged message in
/// raw->b2b_msg/b2b_prn/b2b_time; CRC failures and non-BDS SVIDs are skipped.
fn decode_bdsrawb2b(raw: &mut Raw) -> i32 {
    if raw.len < 84 {
        return -1;
    }
    let b = raw.buff;
    let svid = u1(&b, 14) as i32;
    let crc_ok = u1(&b, 14 + 1) as i32;
    let sat = svid2sat(svid);
    if sat == 0 || mrtk_nav::satpos::satsys(sat).0 != mrtk_nav::satpos::NavSys::Cmp {
        return 0;
    }
    let prn = mrtk_nav::satpos::satsys(sat).1;
    if crc_ok == 0 {
        return 0;
    }
    /* concatenate 16 NAVBits words MSB-first into a 512-bit buffer */
    let mut bits = [0u8; 64];
    for i in 0..16 {
        let w = u4(&b, 20 + i * 4);
        bits[i * 4] = (w >> 24) as u8;
        bits[i * 4 + 1] = (w >> 16) as u8;
        bits[i * 4 + 2] = (w >> 8) as u8;
        bits[i * 4 + 3] = w as u8;
    }
    /* 486-bit PPP-B2b message = bits 12..497, MSB-first */
    let mut msg = [0u8; 61];
    for i in 0..486 {
        let srcbit = 12 + i;
        let bit = (bits[srcbit >> 3] >> (7 - (srcbit & 7))) & 1;
        if bit != 0 {
            msg[i >> 3] |= 1 << (7 - (i & 7));
        }
    }
    raw.b2b_msg = msg;
    raw.b2b_prn = prn;
    raw.b2b_time = raw.time;
    14
}

/// fidelity: decode_bdscnav1 — SBF BDSCNav1(4251) decoded B-CNAV1 ephemeris.
/// PPP-B2b orbit corrections reference the B-CNAV1 IODC/IODE (IODN), which the
/// D1/D2 ephemeris of BDSNav(4081) does not carry. The record goes to ephemeris
/// set 1 as type 2 (CNAV-1, as RINEX 4 CNV1) so it does not replace the D1/D2
/// record in set 0. Upstream gates the decode on the decoder's own seleph;
/// Rust stores unconditionally into the set-1 slot and leaves the selection to
/// the consuming nav (same architecture as the Galileo F/NAV second slot).
/// Angles are in semi-circles; ISC/T_GD have no Do-Not-Use value.
fn decode_bdscnav1(raw: &mut Raw) -> i32 {
    use mrtk_nav::eph::Eph;
    if raw.len < 160 {
        return -1;
    }
    let b = raw.buff;
    let prn = u1(&b, 14) as i32;
    if !(1..=63).contains(&prn) {
        return -1;
    }
    let sat = mrtk_rtcm::msm::satno_of(SYS_CMP, prn);
    if sat == 0 {
        return -1;
    }
    let mut eph = Eph {
        toes: u4(&b, 16) as f64,
        a: r8(&b, 20),
        ..Default::default()
    };
    eph.adot = r8(&b, 28);
    eph.deln = r4(&b, 36) as f64 * PI;
    eph.ndot = r4(&b, 40) as f64 * PI;
    eph.m0 = r8(&b, 44) * PI;
    eph.e = r8(&b, 52);
    eph.omg = r8(&b, 60) * PI;
    eph.omg0 = r8(&b, 68) * PI;
    eph.omgd = r4(&b, 76) as f64 * PI;
    eph.i0 = r8(&b, 80) * PI;
    eph.idot = r4(&b, 88) as f64 * PI;
    eph.cis = r4(&b, 92) as f64;
    eph.cic = r4(&b, 96) as f64;
    eph.crs = r4(&b, 100) as f64;
    eph.crc = r4(&b, 104) as f64;
    eph.cus = r4(&b, 108) as f64;
    eph.cuc = r4(&b, 112) as f64;
    eph.f2 = r4(&b, 120) as f64;
    eph.f1 = r4(&b, 124) as f64;
    eph.f0 = r8(&b, 128);
    eph.sva = u1(&b, 143) as i32; /* SISMAI */
    eph.svh = u1(&b, 144) as i32;
    eph.iode = u1(&b, 145) as i32;
    eph.iodc = u2(&b, 146) as i32;
    eph.tgd[4] = r4(&b, 148) as f64; /* ISC_B1Cd */
    eph.tgd[2] = r4(&b, 152) as f64; /* T_GDB1Cp */
    eph.tgd[3] = r4(&b, 156) as f64; /* T_GDB2ap */
    eph.type_ = 2; /* CNAV-1 */

    /* t_oe / t_oc are BDT seconds of week: take the week nearest the block time */
    let (mut week, tt) = raw.time.gpst2bdt().time2bdt();
    if eph.toes - tt > 302400.0 {
        week -= 1;
    }
    if eph.toes - tt < -302400.0 {
        week += 1;
    }
    eph.week = week;
    eph.toe = Gtime::bdt(week, eph.toes).bdt2gpst();
    let mut toc = Gtime::bdt(week, u4(&b, 116) as f64).bdt2gpst();
    if toc.timediff(&eph.toe) > 302400.0 {
        toc = toc.timeadd(-604800.0);
    }
    if toc.timediff(&eph.toe) < -302400.0 {
        toc = toc.timeadd(604800.0);
    }
    eph.toc = toc;
    eph.ttr = raw.time;

    let idx = (sat - 1) as usize + 231;
    {
        let eph0 = &raw.nav_eph[idx];
        if eph.iode == eph0.iode && eph.iodc == eph0.iodc && eph.toe.timediff(&eph0.toe) == 0.0 {
            return 0;
        }
    }
    eph.sat = sat;
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = 1;
    2
}

fn adj_utcweek_irn(time: Gtime, utc: &mut [f64; 9]) {
    /* fidelity: adj_utcweek — expand the 10-bit NavIC UTC week fields using
    the receiver time. utc[8] is outside upstream's adjustment helper. */
    let week = time.gpst_week();
    utc[3] += ((week / 256) * 256) as f64;
    if utc[3] < week as f64 - 127.0 {
        utc[3] += 256.0;
    } else if utc[3] > week as f64 + 127.0 {
        utc[3] -= 256.0;
    }
    utc[5] += utc[3] / 256.0 * 256.0;
    if utc[5] < utc[3] - 127.0 {
        utc[5] += 256.0;
    } else if utc[5] > utc[3] + 127.0 {
        utc[5] -= 256.0;
    }
}

/// fidelity: decode_navicraw — SBF NAVICRAW(4093), one 37-byte NavIC subframe
/// per block. IDs 1/2/3 in upstream comments refer to human subframe numbers;
/// the wire ID lane uses 0-3 and ephemeris decode triggers on wire ID1.
fn decode_navicraw(raw: &mut Raw) -> i32 {
    if raw.len < 52 {
        return -1;
    }
    let b = raw.buff;
    let svid = u1(&b, 14) as i32;
    let sat = svid2sat(svid);
    if sat == 0 || mrtk_nav::satpos::satsys(sat).0 != mrtk_nav::satpos::NavSys::Irn {
        return -1;
    }
    if u1(&b, 15) == 0 {
        return 0; /* parity/crc error */
    }
    let mut buff = [0u8; 40];
    for i in 0..10 {
        let w = u4(&b, 20 + i * 4);
        setbitu(&mut buff, 32 * i, 32, w);
    }
    let id = getbitu1(&buff, 27, 2) as usize;
    let idx = (sat - 1) as usize;
    raw.subfrm[idx][id * 37..id * 37 + 37].copy_from_slice(&buff[..37]);
    if id == 1 {
        let Some(mut eph) = mrtk_nav::irnraw::decode_irn_eph(&raw.subfrm[idx]) else {
            return 0;
        };
        if !raw.opt.contains("-EPHALL")
            && eph.iode == raw.nav_eph[idx].iode
            && eph.toe.timediff(&raw.nav_eph[idx].toe) == 0.0
        {
            return 0;
        }
        eph.sat = sat;
        raw.nav_eph[idx] = eph;
        raw.ephsat = sat;
        raw.ephset = 0;
        return 2;
    }
    if id == 2 || id == 3 {
        let mut ret = 0;
        if let Some(ion) = mrtk_nav::irnraw::decode_irn_ion(&raw.subfrm[idx]) {
            raw.ion_irn = ion;
            ret = 9;
        }
        if let Some(mut utc) = mrtk_nav::irnraw::decode_irn_utc(&raw.subfrm[idx]) {
            adj_utcweek_irn(raw.time, &mut utc);
            raw.utc_irn = utc;
            ret = 9;
        }
        raw.subfrm[idx][id * 37..id * 37 + 37].fill(0);
        return ret;
    }
    0
}

fn decode_measextra(_raw: &mut Raw) -> i32 {
    /* fidelity: upstream stub — MeasExtra is parsed only for framing and
    intentionally returns no event. */
    0
}

fn decode_pvtgeodetic(raw: &mut Raw) -> i32 {
    if raw.len < 44 {
        return 0;
    }
    let p = &raw.buff[8..];
    let mode = p[6];
    let error = p[7];
    if mode & 0x0f == 0 || error != 0 {
        return 0;
    }
    let lat = r8(p, 8);
    let lon = r8(p, 16);
    let hgt = r8(p, 24);
    if lat < -2.0e10 || lon < -2.0e10 || hgt < -2.0e10 {
        return 0;
    }
    raw.sta_pos = mrtk_core::coord::pos2ecef(&[lat, lon, hgt]);
    5
}

/// fidelity: decode_sbf — frame sync on 0x24 0x40, length check, crc16, dispatch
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
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte < 8 {
        return 0;
    }
    raw.len = u16::from_le_bytes([raw.buff[6], raw.buff[7]]) as usize;
    if raw.len <= 8 || raw.len > raw.buff.len() {
        raw.nbyte = 0;
        return -1;
    }
    if raw.nbyte < raw.len {
        return 0;
    }
    raw.nbyte = 0;
    decode_sbf(raw)
}

/// fidelity: input_sbff — frame-oriented file input with upstream's
/// 4096-byte sync scan limit and block reads. EOF or a short frame read
/// returns -2.
pub fn input_sbff<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    if raw.nbyte == 0 {
        let mut i = 0usize;
        loop {
            let mut data = [0u8; 1];
            if reader.read_exact(&mut data).is_err() {
                return -2;
            }
            raw.buff[0] = raw.buff[1];
            raw.buff[1] = data[0];
            if raw.buff[0] == 0x24 && raw.buff[1] == 0x40 {
                break;
            }
            if i >= 4096 {
                return 0;
            }
            i += 1;
        }
    }
    if reader.read_exact(&mut raw.buff[2..8]).is_err() {
        return -2;
    }
    raw.nbyte = 8;
    raw.len = u16::from_le_bytes([raw.buff[6], raw.buff[7]]) as usize;
    if raw.len <= 8 || raw.len > raw.buff.len() {
        raw.nbyte = 0;
        return -1;
    }
    if reader.read_exact(&mut raw.buff[8..raw.len]).is_err() {
        return -2;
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
        4002 => decode_galnav(raw),
        /* fidelity: SBF_GPSRAWCA — mosaic receivers log the raw GPS C/A
        subframes; upstream decodes them through the same rawca lane as QZS */
        4017 => decode_rawca(raw, SYS_GPS),
        4004 => decode_glonav(raw),
        4026 => decode_glorawca(raw),
        4027 => decode_measepoch(raw),
        4066 => decode_rawca(raw, SYS_QZS),
        4081 => decode_bdsnav(raw),
        5891 => decode_gpsnav(raw),
        4020 => decode_georaw(raw, 0),
        4021 => decode_georaw(raw, 1),
        4022 => decode_galrawfnav(raw),
        4023 => decode_galrawinav(raw),
        4024 => decode_galrawcnav(raw),
        4047 => decode_bdsraw(raw),
        4093 => decode_navicraw(raw),
        4000 => decode_measextra(raw),
        4007 => decode_pvtgeodetic(raw),
        4242 => decode_bdsrawb2b(raw),
        4251 => decode_bdscnav1(raw),
        4069 | 4270 | 4271 => decode_qzsrawl6(raw),
        4095 => decode_qzssnav(raw),
        _ => 0,
    }
}

fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u32) {
    for i in 0..len {
        let bit = (data >> (len - 1 - i)) & 1;
        let idx = (pos + i) / 8;
        let shift = 7 - (pos + i) % 8;
        buff[idx] = (buff[idx] & !(1 << shift)) | ((bit as u8) << shift);
    }
}
fn getbitu24(buff: &[u8], pos: usize, len: usize) -> u32 {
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

/// fidelity: decode_eph — LNAV assembly completion -> ephemeris store with
/// unchanged-message suppression
pub(crate) fn decode_eph(raw: &mut Raw, sat: i32) -> i32 {
    /* adjgpsweek against system time — the fixture lanes are insensitive:
    the ±302400 s toe rollover dominates */
    let eph = mrtk_nav::lnav::decode_frame_eph(&raw.subfrm[(sat - 1) as usize], |week| {
        mrtk_rtcm::ephdec::adjgpsweek(week, mrtk_rtcm::ephdec::timeget())
    });
    let Some(mut eph) = eph else { return 0 };
    if !raw.opt.contains("-EPHALL") {
        let prev = &raw.nav_eph[(sat - 1) as usize];
        if eph.iode == prev.iode
            && eph.iodc == prev.iodc
            && eph.toe.timediff(&prev.toe) == 0.0
            && eph.toc.timediff(&prev.toc) == 0.0
        {
            return 0;
        }
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_ionutc — completed LNAV page-18 ionosphere/UTC transfer
pub(crate) fn decode_ionutc_lnav(raw: &mut Raw, sat: i32, sys: i32) -> i32 {
    let Some((ion, mut utc)) = mrtk_nav::lnav::decode_frame_ionutc(&raw.subfrm[(sat - 1) as usize])
    else {
        return 0;
    };
    mrtk_nav::lnav::adj_utcweek(raw.time, &mut utc);
    if sys == SYS_QZS {
        raw.ion_qzs = ion;
        raw.utc_qzs = utc;
    } else {
        raw.ion_gps = ion;
        raw.utc_gps = utc;
    }
    9
}

/// fidelity: decode_rawca — QZSRawL1CA (4066): parity-stripped subframe
/// assembly (24 bits per 32-bit word), id dispatch
fn decode_rawca(raw: &mut Raw, sys: i32) -> i32 {
    if raw.len < 60 {
        return -1;
    }
    let svid = u1(&raw.buff.clone(), 14) as i32;
    let sat = svid2sat(svid);
    if sat == 0 || satsys_of(sat) != sys {
        return -1;
    }
    if u1(&raw.buff.clone(), 15) == 0 {
        return 0; /* parity/crc error */
    }
    let mut buff = [0u8; 30];
    for i in 0..10 {
        /* 24 x 10 bits w/o parity */
        let w = u4(&raw.buff.clone(), 20 + i * 4) >> 6;
        setbitu(&mut buff, 24 * i, 24, w);
    }
    let id = getbitu24(&buff, 43, 3) as i32;
    if !(1..=5).contains(&id) {
        return -1;
    }
    let idx = (sat - 1) as usize;
    raw.subfrm[idx][(id as usize - 1) * 30..id as usize * 30].copy_from_slice(&buff);
    if id == 3 {
        return decode_eph(raw, sat);
    }
    if id == 4 || id == 5 {
        let ret = decode_ionutc_lnav(raw, sat, sys);
        /* fidelity: upstream clears the next subframe slot after id 4/5 */
        for b in raw.subfrm[idx][id as usize * 30..(id as usize + 1) * 30].iter_mut() {
            *b = 0;
        }
        return ret;
    }
    0
}

fn satsys_of(sat: i32) -> i32 {
    match sat {
        1..=32 => 1,
        33..=59 => 2,
        60..=95 => 4,
        96..=105 => SYS_QZS,
        106..=168 => 32,
        _ => 0,
    }
}

/// fidelity: decode_gpsnav — SBF GPSNav (5891) decoded ephemeris block
fn decode_gpsnav(raw: &mut Raw) -> i32 {
    if raw.len < 140 {
        return -1;
    }
    let b = raw.buff;
    let prn = u1(&b, 14) as i32;
    let sat = mrtk_rtcm::msm::satno_of(SYS_GPS, prn);
    if sat == 0 || !(1..=37).contains(&prn) {
        return -1;
    }
    let week = u2(&b, 12) as i32;
    let mut eph = mrtk_nav::eph::Eph {
        code: u1(&b, 18) as i32,
        sva: u1(&b, 19) as i32,
        svh: u1(&b, 20) as i32,
        flag: u1(&b, 21) as i32,
        iodc: u2(&b, 22) as i32,
        iode: u1(&b, 24) as i32,
        fit: if u1(&b, 26) != 0 { 6.0 } else { 4.0 },
        ..Default::default()
    };
    eph.tgd[0] = r4(&b, 28) as f64;
    let tocs = u4(&b, 32) as f64;
    eph.f2 = r4(&b, 36) as f64;
    eph.f1 = r4(&b, 40) as f64;
    eph.f0 = r4(&b, 44) as f64;
    eph.crs = r4(&b, 48) as f64;
    eph.deln = r4(&b, 52) as f64 * PI;
    eph.m0 = r8(&b, 56) * PI;
    eph.cuc = r4(&b, 64) as f64;
    eph.e = r8(&b, 68);
    eph.cus = r4(&b, 76) as f64;
    eph.a = r8(&b, 80).powi(2);
    eph.toes = u4(&b, 88) as f64;
    eph.cic = r4(&b, 92) as f64;
    eph.omg0 = r8(&b, 96) * PI;
    eph.cis = r4(&b, 104) as f64;
    eph.i0 = r8(&b, 108) * PI;
    eph.crc = r4(&b, 116) as f64;
    eph.omg = r8(&b, 120) * PI;
    eph.omgd = r4(&b, 128) as f64 * PI;
    eph.idot = r4(&b, 132) as f64 * PI;
    let now = mrtk_rtcm::ephdec::timeget();
    eph.week = mrtk_rtcm::ephdec::adjgpsweek(week, now);
    eph.toe = Gtime::gpst(
        mrtk_rtcm::ephdec::adjgpsweek(adjust_wn10(week, u2(&b, 138) as i32), now),
        eph.toes,
    );
    eph.toc = Gtime::gpst(
        mrtk_rtcm::ephdec::adjgpsweek(adjust_wn10(week, u2(&b, 136) as i32), now),
        tocs,
    );
    eph.ttr = raw.time;
    if !raw.opt.contains("-EPHALL") {
        let prev = &raw.nav_eph[(sat - 1) as usize];
        if eph.iode == prev.iode && eph.iodc == prev.iodc {
            return 0;
        }
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_glorawca — SBF GLORAWCA(4026) GLONASS L1CA/L2CA raw
/// navigation string. Assembles the 10-byte strings 1-15 per satellite in
/// raw.subfrm and decodes ephemeris at string 4 through the shared GLONASS
/// string decoder, whose tb-interval iode is what MADOCA SSR corrections
/// reference (unlike the GLONav(4004) decoded-block wire field).
fn decode_glorawca(raw: &mut Raw) -> i32 {
    if raw.len < 32 {
        return -1;
    }
    let b = raw.buff;
    let p = 14usize;
    let svid = u1(&b, p) as i32;
    let sat = svid2sat(svid);
    if sat == 0 || sys_of_sat(sat) != SYS_GLO {
        return if svid == 62 { 0 } else { -1 }; /* svid=62: slot unknown */
    }
    let prn = sat - 32; /* canonical GLO band 33-59 */
    if !(1..=24).contains(&prn) {
        return -1;
    }
    if u1(&b, p + 1) == 0 {
        return 0; /* parity/crc error */
    }
    let mut buff = [0u8; 12];
    for i in 0..3 {
        let v = u4(&b, p + 6 + 4 * i);
        setbitu32(&mut buff, 32 * i, 32, v); /* 85 bits */
    }
    let m = getbitu1(&buff, 1, 4) as usize;
    if !(1..=15).contains(&m) {
        return -1;
    }
    /* the string time sits at an unaligned offset of the byte buffer;
    rust layout: sec i64 LE at 150..158, frac f64 LE at 158..166 */
    let idx = (sat - 1) as usize;
    let sec = i64::from_le_bytes(raw.subfrm[idx][150..158].try_into().unwrap());
    let frac = f64::from_le_bytes(raw.subfrm[idx][158..166].try_into().unwrap());
    let time = Gtime { sec, frac };
    if raw.time.timediff(&time).abs() > 30.0 {
        for byte in raw.subfrm[idx][..40].iter_mut() {
            *byte = 0;
        }
        raw.subfrm[idx][150..158].copy_from_slice(&raw.time.sec.to_le_bytes());
        raw.subfrm[idx][158..166].copy_from_slice(&raw.time.frac.to_le_bytes());
    }
    raw.subfrm[idx][(m - 1) * 10..m * 10].copy_from_slice(&buff[..10]);
    if m != 4 {
        return 0;
    }
    let frame = raw.subfrm[idx];
    let (mut geph, _utc) = match mrtk_nav::glostr::decode_glostr(&frame, raw.time) {
        Some(x) => x,
        None => return 0,
    };
    if geph.sat != sat {
        return -1;
    }
    geph.frq = u1(&b, p + 4) as i32 - 8;
    let gi = (prn - 1) as usize;
    if !raw.opt.contains("-EPHALL") {
        let prev = raw.nav_geph[gi];
        if geph.iode == prev.iode && geph.svh == prev.svh && geph.toe.timediff(&prev.toe) == 0.0 {
            return 0;
        }
    }
    raw.nav_geph[gi] = geph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_glonav — SBF GLONav (4004) decoded ephemeris block
fn decode_glonav(raw: &mut Raw) -> i32 {
    if raw.len < 96 {
        return -1;
    }
    let b = raw.buff;
    let prn = u1(&b, 14) as i32 - 37;
    let sat = mrtk_rtcm::msm::satno_of(SYS_GLO, prn);
    if sat == 0 || !(1..=24).contains(&prn) {
        return -1;
    }
    let week = u2(&b, 12) as i32;
    let mut eph = mrtk_nav::eph::Geph {
        frq: u1(&b, 15) as i32 - 8,
        ..Default::default()
    };
    for k in 0..3 {
        eph.pos[k] = r8(&b, 16 + k * 8) * 1000.0;
        eph.vel[k] = r4(&b, 40 + k * 4) as f64 * 1000.0;
        eph.acc[k] = r4(&b, 52 + k * 4) as f64 * 1000.0;
    }
    eph.gamn = r4(&b, 64) as f64;
    eph.taun = r4(&b, 68) as f64;
    eph.dtaun = r4(&b, 72) as f64;
    let toes = u4(&b, 76) as f64;
    let week_toes = adjust_wn10(week, u2(&b, 80) as i32);
    eph.age = u1(&b, 84) as i32;
    eph.svh = (u1(&b, 85) >> 2) as i32;
    eph.iode = u2(&b, 86) as i32;
    eph.sva = u2(&b, 94) as i32;
    eph.tof = Gtime::gpst(week, u4(&b, 8) as f64 * 0.001);
    eph.toe = Gtime::gpst(week_toes, toes);
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_geph[(prn - 1) as usize].iode {
        return 0;
    }
    eph.sat = sat;
    raw.nav_geph[(prn - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    raw.glo_fcn[(prn - 1) as usize] = (eph.frq + 8) as u8;
    2
}

/// fidelity: decode_galnav — SBF GALNav (4002) decoded ephemeris block;
/// F/NAV goes to ephemeris set 1 like GALRawFNAV
fn decode_galnav(raw: &mut Raw) -> i32 {
    if raw.len < 149 {
        return -1;
    }
    let b = raw.buff;
    let prn = u1(&b, 14) as i32 - 70;
    let sat = mrtk_rtcm::msm::satno_of(SYS_GAL, prn);
    if sat == 0 || !(1..=36).contains(&prn) {
        return -1;
    }
    let mut eph = mrtk_nav::eph::Eph {
        week: u2(&b, 12) as i32,
        ..Default::default()
    };
    let code = u1(&b, 15) as i32;
    if code != 2 && code != 16 {
        return -1;
    }
    eph.code = if code == 2 {
        (1 << 0) | (1 << 2) | (1 << 9)
    } else {
        (1 << 1) | (1 << 8)
    };
    eph.a = r8(&b, 16).powi(2);
    eph.m0 = r8(&b, 24) * PI;
    eph.e = r8(&b, 32);
    eph.i0 = r8(&b, 40) * PI;
    eph.omg = r8(&b, 48) * PI;
    eph.omg0 = r8(&b, 56) * PI;
    eph.omgd = r4(&b, 64) as f64 * PI;
    eph.idot = r4(&b, 68) as f64 * PI;
    eph.deln = r4(&b, 72) as f64 * PI;
    eph.cuc = r4(&b, 76) as f64;
    eph.cus = r4(&b, 80) as f64;
    eph.crc = r4(&b, 84) as f64;
    eph.crs = r4(&b, 88) as f64;
    eph.cic = r4(&b, 92) as f64;
    eph.cis = r4(&b, 96) as f64;
    eph.toes = u4(&b, 100) as f64;
    let tocs = u4(&b, 104) as f64;
    eph.f2 = r4(&b, 108) as f64;
    eph.f1 = r4(&b, 112) as f64;
    eph.f0 = r8(&b, 116);
    let week_toe = adjust_wn12(eph.week, u2(&b, 124) as i32);
    let week_toc = adjust_wn12(eph.week, u2(&b, 126) as i32);
    eph.iode = u2(&b, 128) as i32;
    eph.iodc = 0;
    let health = u2(&b, 130) as i32;
    let mut svh = 0;
    if health & 0x001 != 0 {
        svh |= (health >> 1) & 7;
    }
    if health & 0x010 != 0 {
        svh |= ((health >> 5) & 7) << 6;
    }
    if health & 0x100 != 0 {
        svh |= ((health >> 9) & 7) << 3;
    }
    eph.svh = svh;
    let sva = u1(&b, if code == 2 { 134 } else { 133 }) as i32;
    eph.sva = if sva == 255 { 0 } else { sva };
    if r4(&b, 136) != -2e10f32 {
        eph.tgd[0] = r4(&b, 136) as f64;
    }
    if r4(&b, 140) != -2e10f32 {
        eph.tgd[1] = r4(&b, 140) as f64;
    }
    eph.fit = 0.0;
    eph.toe = Gtime::gpst(week_toe, eph.toes);
    eph.toc = Gtime::gpst(week_toc, tocs);
    eph.ttr = Gtime::gpst(eph.week, u4(&b, 8) as f64 * 0.001);
    let set = if code == 16 { 1usize } else { 0usize };
    let idx = (sat - 1) as usize + 231 * set;
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_eph[idx].iode {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[idx] = eph;
    raw.ephsat = sat;
    raw.ephset = set as i32;
    2
}

/// fidelity: decode_bdsnav — SBF BDSNav (4081) decoded ephemeris block
fn decode_bdsnav(raw: &mut Raw) -> i32 {
    if raw.len < 140 {
        return -1;
    }
    let b = raw.buff;
    let prn = u1(&b, 14) as i32 - 140;
    let sat = mrtk_rtcm::msm::satno_of(SYS_CMP, prn);
    if sat == 0 || !(1..=63).contains(&prn) {
        return -1;
    }
    let mut eph = mrtk_nav::eph::Eph {
        code: 0,
        sva: u1(&b, 18) as i32,
        svh: u1(&b, 19) as i32,
        iodc: u1(&b, 20) as i32,
        iode: u1(&b, 21) as i32,
        ..Default::default()
    };
    eph.tgd[0] = r4(&b, 24) as f64;
    if r4(&b, 28) != -2e10f32 {
        eph.tgd[1] = r4(&b, 28) as f64;
    }
    let tocs = u4(&b, 32) as f64;
    eph.f2 = r4(&b, 36) as f64;
    eph.f1 = r4(&b, 40) as f64;
    eph.f0 = r4(&b, 44) as f64;
    eph.crs = r4(&b, 48) as f64;
    eph.deln = r4(&b, 52) as f64 * PI;
    eph.m0 = r8(&b, 56) * PI;
    eph.cuc = r4(&b, 64) as f64;
    eph.e = r8(&b, 68);
    eph.cus = r4(&b, 76) as f64;
    eph.a = r8(&b, 80).powi(2);
    eph.toes = u4(&b, 88) as f64;
    eph.cic = r4(&b, 92) as f64;
    eph.omg0 = r8(&b, 96) * PI;
    eph.cis = r4(&b, 104) as f64;
    eph.i0 = r8(&b, 108) * PI;
    eph.crc = r4(&b, 116) as f64;
    eph.omg = r8(&b, 120) * PI;
    eph.omgd = r4(&b, 128) as f64 * PI;
    eph.idot = r4(&b, 132) as f64 * PI;
    let week = u2(&b, 12) as i32 - 1356; /* GPS week -> approx BDS week */
    let week_toc = adjust_wn14(week, u2(&b, 136) as i32);
    let week_toe = adjust_wn14(week, u2(&b, 138) as i32);
    eph.week = week_toe;
    eph.fit = 0.0;
    eph.toe = Gtime::bdt(week_toe, eph.toes).bdt2gpst();
    eph.toc = Gtime::bdt(week_toc, tocs).bdt2gpst();
    eph.ttr = raw.time;
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_eph[(sat - 1) as usize].iode {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

/// fidelity: decode_qzssnav — SBF QZSNav (4095) decoded ephemeris block;
/// angles scaled by PI, week via adjust_WN10
fn decode_qzssnav(raw: &mut Raw) -> i32 {
    if raw.len < 140 {
        return -1;
    }
    let b = raw.buff;
    let svid = u1(&b, 14) as i32;
    let sat = svid2sat(svid);
    if sat == 0 {
        return -1;
    }
    let mut eph = mrtk_nav::eph::Eph::default();
    let week = u2(&b, 12) as i32;
    eph.code = u1(&b, 18) as i32;
    eph.sva = u1(&b, 19) as i32;
    eph.svh = u1(&b, 20) as i32;
    eph.iodc = u2(&b, 22) as i32;
    eph.iode = u1(&b, 24) as i32;
    eph.fit = if u1(&b, 26) != 0 { 4.0 } else { 2.0 };
    if r4(&b, 28) != -2e10f32 {
        eph.tgd[0] = r4(&b, 28) as f64;
    }
    let toc = u4(&b, 32) as f64;
    eph.f2 = r4(&b, 36) as f64;
    eph.f1 = r4(&b, 40) as f64;
    eph.f0 = r4(&b, 44) as f64;
    eph.crs = r4(&b, 48) as f64;
    eph.deln = r4(&b, 52) as f64 * PI;
    eph.m0 = r8(&b, 56) * PI;
    eph.cuc = r4(&b, 64) as f64;
    eph.e = r8(&b, 68);
    eph.cus = r4(&b, 76) as f64;
    eph.a = r8(&b, 80).powi(2);
    eph.toes = u4(&b, 88) as f64;
    eph.cic = r4(&b, 92) as f64;
    eph.omg0 = r8(&b, 96) * PI;
    eph.cis = r4(&b, 104) as f64;
    eph.i0 = r8(&b, 108) * PI;
    eph.crc = r4(&b, 116) as f64;
    eph.omg = r8(&b, 120) * PI;
    eph.omgd = r4(&b, 128) as f64 * PI;
    eph.idot = r4(&b, 132) as f64 * PI;
    eph.week = adjust_wn10(week, u2(&b, 136) as i32);
    eph.toe = Gtime::gpst(adjust_wn10(week, u2(&b, 138) as i32), eph.toes);
    eph.toc = Gtime::gpst(eph.week, toc);
    eph.ttr = raw.time;
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_eph[(sat - 1) as usize].iode {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    raw.ephset = 0;
    2
}

fn r4(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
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
