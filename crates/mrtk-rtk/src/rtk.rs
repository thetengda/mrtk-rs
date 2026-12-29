//! RTK relative positioning engine core.
//! fidelity: src/pos/mrtk_rtkpos.c — kinematic L1+L2 non-IFLC GPS chain:
//! zdres/selsat/udpos/udbias/ddres/filter/restamb/resamb_LAMBDA.
//! current scope: the kinematic non-IFLC chain with continuous AR, optional
//! dynamics states, per-satellite ionosphere states, and partial multi-GNSS
//! selection logic. Hard limits remain: BDS is outside MAXSAT, multi-channel
//! VRS reference/facility handling is incomplete, and tropospheric-gradient/
//! complete validation coverage is not claimed.
//! Column-major covariance matrices matching upstream layout.

use crate::lambda::lambda;
use mrtk_core::coord::{ecef2pos, geodist, satazel, CLIGHT};
use mrtk_core::linalg::Mat;
use mrtk_io::{rinex_obs::Obs, sig::satno2sysprn, sigplan::obs_snr_units, NavSys};
use mrtk_models::atmos::{tropmapf, tropmodel};
use mrtk_nav::satpos::satpos_eph;
use mrtk_nav::Nav;

/// solver storage width for the currently ported lane. upstream b9bf builds
/// NFREQ=5 and derives the active width dynamically in prcopt.nf. The Rust
/// residual/detector/AR loops now consume that dynamic width, but storage is
/// still capped at three here: wider upstream configurations are clamped and
/// the complete NFREQ=5 architecture remains open.
pub const NFREQ: usize = 3;

/// configured frequency count, clamped to the solver storage width.
fn configured_nf(opt: &RtkOptions) -> usize {
    opt.nf.clamp(1, NFREQ)
}

/// upstream NF(opt): the ionosphere-free linear combination solver collapses
/// its measurement vector to one combined frequency; otherwise prcopt.nf is
/// the active width. State storage itself remains compile-time NFREQ wide.
pub fn active_nf(opt: &RtkOptions) -> usize {
    if opt.ionoopt == 3 {
        1
    } else {
        configured_nf(opt)
    }
}

fn sysbit_for_sat(sat: i32) -> u8 {
    match satno2sysprn(sat).map(|(sys, _)| sys) {
        Some(NavSys::Gps) => 1,
        Some(NavSys::Sbs) => 2,
        Some(NavSys::Glo) => 4,
        Some(NavSys::Gal) => 8,
        Some(NavSys::Qzs) => 16,
        Some(NavSys::Cmp) => 32,
        Some(NavSys::Irn) => 64,
        None => 0,
    }
}
pub const MAXSAT: usize = 105; // canonical GPS/GLO/GAL/QZSS numbering; the current engine lane filters to GPS/QZSS
/// highest GPS sat number in the currently indexed GPS/QZSS lane
pub const MAXSATGPS: usize = 32;
pub const NP: usize = 9;
// fidelity: upstream NP(opt) is 9 with dynamics, 3 without (mrtk_rtkpos.c:96).
// we use the 9-slot pos/vel/acc layout unconditionally — in the dynamics-off
// lane slots 3-8 stay zero-valued/zero-variance and the filter ix-compression
// (x!=0 && P>0 — upstream mrtk_mat.c filter semantics, implemented in
// filter_joseph) excludes them, so the wider layout is mathematically
// transparent there
/// per-satellite ionosphere-state index — fidelity: upstream II(s,opt)
/// (mrtk_vrs.c:99). L1 ionospheric delay in meters, one state per satellite.
/// fidelity note: upstream includes these only when ionoopt is EST/EST_ADPT
/// (the vrs lane configuration); the wider layout is unconditional here — in
/// lanes without iono estimation the states stay zero-valued/zero-variance and
/// the filter ix-compression excludes them, same doctrine as the dynamics slots
pub fn ii(sat: i32) -> usize {
    NP + (sat as usize - 1)
}
pub const NR: usize = NP + MAXSAT; // pos/vel/acc + per-satellite ionosphere states
pub const NX: usize = NR + MAXSAT * NFREQ;

const VAR_POS: f64 = 30.0 * 30.0;
// fidelity: upstream initial variances (mrtk_rtkpos.c:81-82)
const VAR_VEL: f64 = 10.0 * 10.0;
const VAR_ACC: f64 = 10.0 * 10.0;

/// fidelity: upstream mrtk_vrs.c qfrtk — F-distribution ratio-test thresholds by
/// significance level row (0:0.1% 1:0.5% 2:1% 3:5% 4:10% 5:20%) and ambiguity
/// count column (nb-1, clamped); the threshold falls with nb
#[rustfmt::skip]
const QFRTK: [[f64; 60]; 6] = [
    [405284.07, 999.00, 141.11, 53.44, 29.75, 20.03, 15.02, 12.05, 10.11, 8.75, 7.76, 7.00, 6.41, 5.93, 5.54,
     5.20, 4.92, 4.68, 4.47, 4.29, 4.13, 3.98, 3.85, 3.74, 3.63, 3.53, 3.44, 3.36, 3.29, 3.22,
     3.15, 3.09, 3.04, 2.98, 2.93, 2.89, 2.84, 2.80, 2.76, 2.73, 2.69, 2.66, 2.63, 2.60, 2.57,
     2.54, 2.51, 2.49, 2.46, 2.44, 2.42, 2.40, 2.38, 2.36, 2.34, 2.32, 2.30, 2.28, 2.27, 2.25],
    [16210.72, 199.00, 47.47, 23.15, 14.94, 11.07, 8.89, 7.50, 6.54, 5.85, 5.32, 4.91, 4.57, 4.30, 4.07,
     3.87, 3.71, 3.56, 3.43, 3.32, 3.22, 3.12, 3.04, 2.97, 2.90, 2.84, 2.78, 2.72, 2.67, 2.63,
     2.58, 2.54, 2.51, 2.47, 2.44, 2.41, 2.38, 2.35, 2.32, 2.30, 2.27, 2.25, 2.23, 2.21, 2.19,
     2.17, 2.15, 2.13, 2.11, 2.10, 2.08, 2.07, 2.05, 2.04, 2.02, 2.01, 2.00, 1.99, 1.97, 1.96],
    [4052.18, 99.00, 29.46, 15.98, 10.97, 8.47, 6.99, 6.03, 5.35, 4.85, 4.46, 4.16, 3.91, 3.70, 3.52,
     3.37, 3.24, 3.13, 3.03, 2.94, 2.86, 2.78, 2.72, 2.66, 2.60, 2.55, 2.51, 2.46, 2.42, 2.39,
     2.35, 2.32, 2.29, 2.26, 2.23, 2.21, 2.18, 2.16, 2.14, 2.11, 2.09, 2.08, 2.06, 2.04, 2.02,
     2.01, 1.99, 1.98, 1.96, 1.95, 1.94, 1.92, 1.91, 1.90, 1.89, 1.88, 1.87, 1.86, 1.85, 1.84],
    [161.45, 19.00, 9.28, 6.39, 5.05, 4.28, 3.79, 3.44, 3.18, 2.98, 2.82, 2.69, 2.58, 2.48, 2.40,
     2.33, 2.27, 2.22, 2.17, 2.12, 2.08, 2.05, 2.01, 1.98, 1.96, 1.93, 1.90, 1.88, 1.86, 1.84,
     1.82, 1.80, 1.79, 1.77, 1.76, 1.74, 1.73, 1.72, 1.70, 1.69, 1.68, 1.67, 1.66, 1.65, 1.64,
     1.63, 1.62, 1.62, 1.61, 1.60, 1.59, 1.58, 1.58, 1.57, 1.56, 1.56, 1.55, 1.55, 1.54, 1.53],
    [39.86, 9.00, 5.39, 4.11, 3.45, 3.05, 2.78, 2.59, 2.44, 2.32, 2.23, 2.15, 2.08, 2.02, 1.97,
     1.93, 1.89, 1.85, 1.82, 1.79, 1.77, 1.74, 1.72, 1.70, 1.68, 1.67, 1.65, 1.63, 1.62, 1.61,
     1.59, 1.58, 1.57, 1.56, 1.55, 1.54, 1.53, 1.52, 1.51, 1.51, 1.50, 1.49, 1.48, 1.48, 1.47,
     1.46, 1.46, 1.45, 1.45, 1.44, 1.44, 1.43, 1.43, 1.42, 1.42, 1.41, 1.41, 1.40, 1.40, 1.40],
    [9.47, 4.00, 2.94, 2.48, 2.23, 2.06, 1.94, 1.86, 1.79, 1.73, 1.69, 1.65, 1.61, 1.58, 1.56,
     1.54, 1.52, 1.50, 1.48, 1.47, 1.45, 1.44, 1.43, 1.42, 1.41, 1.40, 1.39, 1.38, 1.37, 1.36,
     1.36, 1.35, 1.34, 1.34, 1.33, 1.33, 1.32, 1.32, 1.31, 1.31, 1.30, 1.30, 1.30, 1.29, 1.29,
     1.28, 1.28, 1.28, 1.27, 1.27, 1.27, 1.26, 1.26, 1.26, 1.26, 1.25, 1.25, 1.25, 1.25, 1.24],
];

/// fidelity: upstream mrtk_vrs.c:108 chisqr — chi-square table alpha=0.001 used to
/// normalize the carrier-residual validation value (vv / chisqr[cnt-NP-1])
#[rustfmt::skip]
pub(crate) const CHISQR: [f64; 100] = [
    10.8, 13.8, 16.3, 18.5, 20.5, 22.5, 24.3, 26.1, 27.9, 29.6, 31.3, 32.9, 34.5, 36.1, 37.7, 39.3, 40.8,
    42.3, 43.8, 45.3, 46.8, 48.3, 49.7, 51.2, 52.6, 54.1, 55.5, 56.9, 58.3, 59.7, 61.1, 62.5, 63.9, 65.2,
    66.6, 68.0, 69.3, 70.7, 72.1, 73.4, 74.7, 76.0, 77.3, 78.6, 80.0, 81.4, 82.7, 84.0, 85.4, 86.7, 88.0,
    89.3, 90.6, 91.9, 93.3, 94.7, 96.0, 97.4, 98.7, 100.0, 101.0, 102.0, 103.0, 104.0, 105.0, 107.0, 108.0, 109.0,
    110.0, 111.0, 112.0, 113.0, 114.0, 115.0, 116.0, 118.0, 119.0, 120.0, 121.0, 122.0, 123.0, 124.0, 125.0, 126.0, 127.0,
    128.0, 129.0, 130.0, 131.0, 132.0, 133.0, 134.0, 135.0, 136.0, 137.0, 138.0, 139.0, 140.0, 141.0, 142.0,
];

const EFACT_GPS: f64 = 1.0;
#[allow(dead_code)]
const ERR_CBIAS: f64 = 0.3;
const REL_HUMI: f64 = 0.0;

#[inline]
pub fn ib(sat: i32, f: usize) -> usize {
    NR + MAXSAT * f + (sat as usize - 1)
}

pub struct RtkOptions {
    pub elmin: f64,       // rad
    pub eratio: [f64; 3], // code/phase error ratio per freq
    pub err: [f64; 8],    // measurement error model params
    pub std: [f64; 3],    // initial phase bias std
    pub prn: [f64; 5],    // process noise — [3]/[4]: accel horizontal/vertical
    pub arthres: f64,     // ratio test threshold (thresar[0])
    /// fidelity: prcopt alphaar — significance-level row into QFRTK; when
    /// alphaar_qf is true the nb-dependent table replaces the fixed arthres
    /// (upstream vrs/rtk validation semantics)
    pub alphaar: usize,
    /// fidelity: upstream armaxdelsat — partial-AR satellite-exclusion trials:
    /// when the full-set fix fails, retry with satellites excluded one at a time
    /// (lowest elevation first) up to this many; 0 disables
    pub armaxdelsat: usize,
    /// fidelity: upstream maxinno_ext[4] (fix_chi_square=5.0) — the fixed solution is
    /// accepted only when the post-fix carrier-residual chi-square (normalized by the
    /// chisqr table) is below this; wrong integer lanes inflate post-fix residuals
    /// and are rejected here. 0 disables the gate.
    pub fixchi: f64,
    /// fidelity: upstream maxinno_ext[0..4] — individual normalized residual,
    /// dispersive, non-dispersive, hold-chi and fix-chi thresholds consumed by
    /// VRS filter2/residual_test.
    pub maxinno_ext: [f64; 5],
    /// fidelity: upstream adaptive-filter controls for estimated ionosphere and
    /// position/velocity/acceleration process noise.
    pub forgetion: f64,
    pub afgainion: f64,
    pub prnadpt: bool,
    pub forgetpva: f64,
    pub afgainpva: f64,
    /// fidelity: prcopt thresar[1] — posvar gate: AR skipped when mean position variance
    /// exceeds this (default 0.9999 upstream); <=0 disables the gate
    pub thresar1: f64,
    pub maxout: u32,
    /// fidelity: opt.maxinno — innovation pre-rejection threshold (phase, m)
    pub maxinno: f64,
    /// fidelity: opt.maxinno_code — code-specific threshold; <0 falls back to maxinno
    pub maxinno_code: f64,
    /// fidelity: prcopt thresslip — geometry-free phase-jump slip threshold
    /// in meters (upstream default 0.05); zero disables the detector
    pub thresslip: f64,
    /// fidelity: prcopt thresdop — Doppler/carrier-rate slip threshold in
    /// cycle/s; zero disables the detector (upstream default)
    pub thresdop: f64,
    pub minlock: i32,
    pub sclkstab: f64,
    /// fidelity: upstream prcopt.ionoopt. RTK variance uses IONOOPT_IFLC(3)
    /// for the upstream 3² IFLC noise amplification.
    pub ionoopt: i32,
    /// fidelity: upstream ionoopt>=IONOOPT_EST (vrs conf: est-adaptive) —
    /// per-satellite ionospheric delay states injected into the DD residuals
    pub iono_est: bool,
    /// fidelity: upstream ionoopt==IONOOPT_EST_ADPT — adaptive per-satellite
    /// ionosphere process noise driven by filter2 vd vd'.
    pub iono_adaptive: bool,
    /// fidelity: upstream prnionomax — adaptive process-noise clamp (m/sqrt(s))
    pub prnionomax: f64,
    /// fidelity: upstream opt.beta — ionosphere Gauss-Markov AR(1) decay time
    /// constant (s); ki=exp(-|tt|/beta) scales the iono state mean and its
    /// covariance blocks per epoch (mrtk_vrs.c:362-441). 0 disables. vrs conf
    /// iono_time_const=10.0
    pub beta: f64,
    /// fidelity: prcopt elmaskar — elevation mask for AR pair eligibility (rad);
    /// defaults to elmin when zero (upstream elmaskar_ fallback semantics)
    pub elmaskar: f64,
    /// fidelity: prcopt glomodear — GLO_ARMODE_OFF(0)/ON(1): GLONASS phase biases
    /// only form DD pairs when ON (FDMA channel-dependent biases otherwise)
    pub glomodear: i32,
    /// fidelity: prcopt bdsmodear — BDS AR switch
    pub bdsmodear: i32,
    /// fidelity: prcopt modear — ambiguity-resolution mode (0:off,
    /// 1:continuous, 2:instantaneous, 3:fix-and-hold). Upstream gates the whole
    /// LAMBDA lane on modear != ARMODE_OFF; mode 2 instantaneous reset is
    /// implemented in udbias. IFLC cross-frequency slip merging remains open.
    pub modear: i32,
    /// fidelity: prcopt minfixsats — minimum satellites of the DD search
    pub minfixsats: i32,
    /// fidelity: prcopt.mode — upstream PMODE numbering (DGPS=1, kinematic=2,
    /// static=3). Static mode keeps the position state fixed after
    /// first initialization instead of re-seeding it every epoch (udpos).
    pub mode: i32,
    /// fidelity: prcopt.ru — fixed-mode rover antenna position (ECEF m). PMODE_FIXED
    /// reinitializes the three position states to this position with 1e-8 variance
    /// every epoch before any other udpos branch.
    pub ru: [f64; 3],
    /// fidelity: prcopt.dynamics — kinematic-with-dynamics propagates position
    /// states (init once, process noise); without dynamics upstream re-seeds the
    /// position from the per-epoch single solution EVERY epoch (mrtk_rtkpos.c:578)
    pub dynamics: bool,
    /// fidelity: prcopt modear==ARMODE_FIXHOLD — pin fixed ambiguities as
    /// pseudo-measurements after minfix consecutive fixes (upstream vrs default)
    pub fixhold: bool,
    /// fidelity: prcopt elmaskhold — elevation gate for held ambiguities (rad)
    pub elmaskhold: f64,
    /// fidelity: prcopt varholdamb — hold pseudo-measurement variance (cycle^2);
    /// <=0/non-finite falls back to 0.001 (upstream #564 semantics)
    pub varholdamb: f64,
    /// fidelity: prcopt minfix — consecutive fixed epochs before hold engages
    pub minfix: i32,
    /// fidelity: prcopt.nf — active measurement width. Storage remains the
    /// compile-time NFREQ lane width, while residual layout, detectors, bias
    /// updates and AR scans use this dynamic width like upstream NF(opt).
    pub nf: usize,
    /// fidelity: prcopt.posopt — positioning option extensions. VRS uses
    /// index 10 (GPS frequency pair) and 12 (QZSS frequency pair).
    pub posopt: [i32; 13],
    /// fidelity: prcopt.intpref — interpolate base-station residuals to the
    /// rover epoch between neighboring reference observation epochs.
    pub intpref: bool,
    /// fidelity: prcopt.maxtdiff — maximum age of differential correction (s).
    /// intpres gives up when the wider rover-reference span exceeds twice this.
    pub maxtdiff: f64,
    /// rover/base SNR masks — fidelity: opt.snrmask consumed by zdres_sat.
    pub snrmask: mrtk_core::misc::SnrMask,
}

impl Default for RtkOptions {
    fn default() -> Self {
        RtkOptions {
            elmin: 15.0f64.to_radians(),
            eratio: [100.0, 100.0, 0.0],
            err: [100.0, 0.003, 0.003, 0.0, 1.0, 0.0, 0.0, 0.0],
            std: [30.0, 0.03, 30.0],
            prn: [1e-4, 1e-3, 1e-4, 0.2, 0.1],
            arthres: 3.0,
            alphaar: 6,
            armaxdelsat: 0,
            fixchi: 0.0,
            maxinno_ext: [0.0; 5],
            forgetion: 0.0,
            afgainion: 0.0,
            prnadpt: false,
            forgetpva: 0.0,
            afgainpva: 0.0,
            thresar1: 0.9999,
            maxout: 5,
            maxinno: 30.0,
            maxinno_code: -1.0,
            thresslip: 0.05,
            thresdop: 0.0,
            minlock: 0,
            sclkstab: 5e-12,
            ionoopt: 0,
            iono_est: false,
            iono_adaptive: false,
            prnionomax: 0.05,
            beta: 0.0,
            elmaskar: 0.0,
            glomodear: 0,
            bdsmodear: 0,
            modear: 0,
            minfixsats: 0,
            mode: 0,
            ru: [0.0; 3],
            dynamics: false,
            fixhold: false,
            elmaskhold: 0.0,
            varholdamb: 0.001,
            minfix: 0,
            nf: 2,
            posopt: [0; 13],
            intpref: false,
            maxtdiff: 30.0,
            snrmask: mrtk_core::misc::SnrMask::default(),
        }
    }
}

/// per-satellite filter bookkeeping (subset of upstream ssat_t)
#[derive(Clone, Copy, Default)]
pub struct Ssat {
    /// fidelity: ssat_t.sys — system bitmask for test_sys constellation grouping in ddidx
    /// (1=GPS 2=SBS 4=GLO 8=GAL 16=QZS 32=CMP 64=IRN per upstream assignments)
    pub sys: u8,
    /// valid-satellite flag from the consumed SPP seed — fidelity: ssat_t.vs.
    pub vs: bool,
    pub azel: [f64; 2],
    pub slip: [u8; NFREQ],
    pub half: [bool; NFREQ],
    pub lock: [i32; NFREQ],
    pub outc: [u32; NFREQ],
    /// cycle-slip count — fidelity: ssat_t.slipc, incremented in the relpos
    /// epilogue whenever the low slip bit is set.
    pub slipc: [u32; NFREQ],
    pub rejc: [u8; NFREQ],
    /// phase-bias reset marker written when VRS udbias_ppp initializes a new
    /// ambiguity state. fidelity: ssat_t.pbreset.
    pub pbreset: [u8; NFREQ],
    pub fix: [u8; NFREQ],
    pub vsat: [u8; NFREQ],
    /// rover signal strength in upstream uint16 0.001 dBHz storage units.
    /// fidelity: ssat_t.snr, written for paired rover satellites in the
    /// unconditional relpos epilogue reached after temporal update.
    pub snr: [u16; NFREQ],
    /// latest DD pseudorange residuals in meters — fidelity: ssat_t.resp.
    pub resp: [f64; NFREQ],
    /// latest DD carrier-phase residuals in meters — fidelity: ssat_t.resc.
    pub resc: [f64; NFREQ],
    /// previous phase time per receiver/frequency (seconds-of-week-scale f64,
    /// 0=unset) — fidelity: ssat_t.pt for the detslp_ll same-epoch guard
    pub pt: [[f64; NFREQ]; 2],
    /// previous single-difference geometry-free phase in meters for L1-L(k+1).
    /// fidelity: ssat_t.gf used by detslp_gf
    pub gf: [f64; NFREQ - 1],
    /// previous carrier phase per receiver/frequency in cycles.
    /// fidelity: ssat_t.ph used by detslp_dop
    pub ph: [[f64; NFREQ]; 2],
    /// previous observation code per frequency/receiver (0:rover,1:base).
    /// fidelity: ssat_t.codeprev; values use the RINEX-facing packed two-byte
    /// suffix representation, so equality has the same tracking-change meaning.
    pub codeprev: [[u16; 2]; NFREQ],
}

/// Per-satellite SPP seed row consumed by relative positioning.
/// fidelity: the ssat_t fields upstream pntpos writes before relpos.
#[derive(Debug, Clone, Copy, Default)]
pub struct RtkSppSeedSat {
    pub sat: i32,
    /// azimuth/elevation in radians.
    pub azel: [f64; 2],
    /// final estpos accepted-input flag written to ssat_t.vs.
    pub valid: bool,
    /// primary SNR in upstream uint16 0.001 dBHz storage units.
    pub snr: u16,
}

impl RtkSppSeedSat {
    pub fn new(sat: i32, azel: [f64; 2], valid: bool, snr_dbhz: f64) -> Self {
        let snr = if snr_dbhz <= 0.0 {
            0
        } else {
            (snr_dbhz / 0.001 + 0.5).trunc() as u16
        };
        Self {
            sat,
            azel,
            valid,
            snr,
        }
    }
}

/// Per-epoch SPP seed consumed by relative positioning. fidelity: the sol_t and
/// ssat_t state that upstream rtkpos receives from its mandatory pntpos seed.
#[derive(Debug, Clone, Default)]
pub struct RtkSppSeed {
    /// receiver-clock-corrected solution time. fidelity: sol_t::time written
    /// by the mandatory pntpos seed and preserved by rtkpos output.
    pub time: mrtk_core::time::Gtime,
    pub rr: [f64; 3],
    pub vel: [f64; 3],
    /// receiver clock biases in seconds. fidelity: sol_t::dtr seed state used
    /// by conventional RTK `$CLK` solution-status output.
    pub dtr: [f64; 7],
    /// Input-order satellite rows. The row shape avoids depending on whether
    /// the caller's SPP adapter dropped zero-pseudorange rows.
    pub sats: Vec<RtkSppSeedSat>,
}

pub struct Rtk {
    pub opt: RtkOptions,
    pub x: Vec<f64>,
    pub p: Vec<f64>, // col-major nx x nx
    /// adaptive process-noise matrix. fidelity: rtk_t.Q used by VRS udpos/udion;
    /// zero means the nominal process noise is used until filter2 adapts it.
    pub q: Vec<f64>,
    pub xa: Vec<f64>,
    pub pa: Vec<f64>,
    pub rb: [f64; 3],
    /// latest epoch interval in seconds. fidelity: rtk_t.tt; unlike upstream
    /// the value is computed in process_epoch because postpos owns the SPP seed.
    pub tt: f64,
    /// previous receiver-clock-corrected SPP solution time used to compute tt.
    prev_sol_time: mrtk_core::time::Gtime,
    pub ssat: Vec<Ssat>,
    pub ratio: f64,
    /// latest phase-code common offset in meters. fidelity: rtk_t.com_bias
    /// consumed by VRS set_init_pb/reference retry (retry itself remains open).
    pub com_bias: f64,
    pub nfix: usize,
    /// fidelity: rtk_t.nb_ar — DD pair count of the last search (0 when aborted)
    pub nb_ar: usize,
    /// rover-satellite count and ECEF position covariance exposed in sol_t.
    /// Updated by process_epoch after the fixed/float solution is selected.
    pub sol_ns: usize,
    /// upstream SOLQ value selected by relpos: FIX=1, FLOAT=2, DGPS=4,
    /// NONE=0. process_epoch still returns the fixed bool for compatibility.
    pub sol_stat: i32,
    pub sol_qr: [f64; 6],
    /// age of differential in seconds. fidelity: rtk_t.sol.age for a static
    /// base — raw rover observation time minus raw base observation time.
    pub sol_age: f64,
    /// receiver antenna pcv (rover/base) — fidelity: opt.pcvr chain; None = no
    /// correction (upstream zeroes anttype when the type is not found in the atx)
    pub pcv_rover: Option<mrtk_models::antenna::Pcv>,
    pub pcv_base: Option<mrtk_models::antenna::Pcv>,
    /// previous reference epoch kept by intpres. fidelity: upstream static
    /// obsb — refreshed only on the first call or when the current reference
    /// is at the rover epoch, never after a successful interpolation.
    intpres_obsb: Vec<Obs>,
}

fn initx(x: &mut [f64], p: &mut [f64], xi: f64, var: f64, i: usize) {
    x[i] = xi;
    for j in 0..NX {
        p[i + j * NX] = if i == j { var } else { 0.0 };
        p[j + i * NX] = if i == j { var } else { 0.0 };
    }
}

impl Rtk {
    pub fn new(rb: [f64; 3], opt: RtkOptions) -> Self {
        Rtk {
            opt,
            x: vec![0.0; NX],
            p: vec![0.0; NX * NX],
            q: vec![0.0; NX * NX],
            xa: vec![0.0; NX],
            pa: vec![0.0; NX * NX],
            rb,
            tt: 0.0,
            prev_sol_time: mrtk_core::time::Gtime::default(),
            ssat: vec![Ssat::default(); MAXSAT],
            ratio: 0.0,
            com_bias: 0.0,
            nfix: 0,
            nb_ar: 0,
            sol_ns: 0,
            sol_stat: 0,
            sol_qr: [0.0; 6],
            sol_age: 0.0,
            pcv_rover: None,
            pcv_base: None,
            intpres_obsb: Vec::new(),
        }
    }
}

/// measurement error variance. fidelity: varerr rtkpos.c:448-509 (non-IFLC, snr term off)
pub fn varerr(el: f64, bl: f64, dt: f64, f: usize, opt: &RtkOptions) -> f64 {
    varerr_nf(el, bl, dt, f, opt, NFREQ)
}

/// nf-parametrized variant — the upstream compile-time NFREQ is 5 in the b9bf
/// matrix while this crate default-builds the 2-frequency RTK lane. The
/// no-SNR/system arguments use the upstream zero-deficit baseline.
pub fn varerr_nf(el: f64, bl: f64, dt: f64, f: usize, opt: &RtkOptions, nf: usize) -> f64 {
    varerr_full(0x01, el, 45.0, 45.0, bl, dt, f, opt, nf)
}

/// fidelity: upstream mrtk_rtkpos.c varerr — single-differenced measurement
/// variance including per-constellation factors, C/N0 weighting and the IFLC
/// 3² amplification. `sys` is the upstream SYS_* bitmask; SNR inputs are dBHz.
#[allow(clippy::too_many_arguments)]
pub fn varerr_full(
    sys: u8,
    el: f64,
    snr_rover: f64,
    snr_base: f64,
    bl: f64,
    dt: f64,
    f: usize,
    opt: &RtkOptions,
    nf: usize,
) -> f64 {
    let frq = f % nf;
    let code = f >= nf;
    let c = opt.err[3] * bl / 1e4;
    let d = CLIGHT * opt.sclkstab * dt;
    let mut fact = if code {
        if opt.eratio[frq] > 0.0 {
            opt.eratio[frq]
        } else {
            opt.eratio[0]
        }
    } else if opt.eratio[frq] > 0.0 && opt.eratio[0] > 0.0 {
        opt.eratio[frq] / opt.eratio[0]
    } else {
        1.0
    };
    fact *= match sys {
        0x04 => 1.5, // SYS_GLO
        0x02 => 3.0, // SYS_SBS
        0x40 => 1.5, // SYS_IRN
        _ => EFACT_GPS,
    };
    let a = fact * opt.err[1];
    let b = fact * opt.err[2];
    let sinel = el.sin();
    let mut var = 2.0 * (a * a + b * b / sinel / sinel + c * c) + d * d;
    if opt.err[6] > 0.0 {
        let e = fact * opt.err[6];
        let snr_max = opt.err[5];
        let dr = snr_max - snr_rover;
        let db = snr_max - snr_base;
        var += e
            * e
            * (10.0f64.powf(0.1 * if dr > 0.0 { dr } else { 0.0 })
                + 10.0f64.powf(0.1 * if db > 0.0 { db } else { 0.0 }));
    }
    if opt.ionoopt == 3 {
        var *= 3.0 * 3.0;
    }
    var
}

/// fidelity: VRS varerr normal measurement model. The virtual-reference
/// engine does not use the conventional single-difference factor 2, baseline,
/// receiver-clock, or SNR terms; phase eratio is not scaled relative to L1.
fn varerr_vrs(sys: u8, el: f64, f: usize, opt: &RtkOptions, nf: usize) -> f64 {
    let mut fact = 1.0;
    if f >= nf {
        fact = opt.eratio[f - nf];
        if fact <= 0.0 {
            fact = opt.eratio[0];
        }
    }
    fact *= match sys {
        0x04 => 1.5, // SYS_GLO
        0x02 => 3.0, // SYS_SBS
        _ => EFACT_GPS,
    };
    let a = fact * opt.err[1];
    let b = fact * opt.err[2];
    let sinel = el.sin();
    let mut var = a * a + b * b / sinel / sinel;
    if opt.ionoopt == 3 {
        var *= 3.0;
    }
    var
}

fn slot_frequency(sat: i32, slot: usize) -> f64 {
    let sys = sysbit_for_sat(sat) as u32;
    let fnum = mrtk_io::sigplan::freq_idx2freq_num(sys, slot, None);
    let f = mrtk_io::sigplan::freq_num2freq(sys, fnum, 0, None);
    if f > 0.0 {
        f
    } else {
        match slot {
            0 => 1.57542e9,
            _ => 1.2276e9,
        }
    }
}

/// frequency of the actual observation code stored in a slot. fidelity:
/// upstream sat2freq(sat,obscode(obs,e),nav); the slot layout alone is not
/// sufficient because CLAS/VRS rearranges QZSS L2 and Galileo E5a.
fn obs_frequency(obs: &Obs, slot: usize) -> f64 {
    let sys = sysbit_for_sat(obs.sat) as u32;
    let code = mrtk_io::sigplan::canonical_obs_code(obs.code[slot]);
    if code != 0 {
        let fnum = mrtk_io::sigplan::code2freq_num(code);
        let f = mrtk_io::sigplan::freq_num2freq(sys, fnum, 0, None);
        if f > 0.0 {
            return f;
        }
    }
    slot_frequency(obs.sat, slot)
}

/// UD residuals per satellite per frequency. fidelity: zdres_sat (non-IFLC path)
#[allow(clippy::too_many_arguments)]
fn zdres_sat(
    base: usize,
    r: f64,
    obs: &Obs,
    el: f64,
    dant: &[f64; NFREQ],
    opt: &RtkOptions,
    y: &mut [f64],
    freq: &mut [f64],
) {
    let nf = active_nf(opt);
    // fidelity: per-satellite slot frequencies via the sigplan obsdef —
    // the earlier hardcode (slot0=L1/slot1=L2 for all sats) misconverted QZSS slot1,
    // whose default band order is L1/L5/L2/L6 (upstream obsdef_t): the L5 phase
    // was scaled at the L2 wavelength, a ~1.55e6 m residual per epoch that
    // poisoned every QZSS double difference (12-23)
    // fidelity: upstream zdres_sat pair selection — clas_osr_selfreqpair
    // plus the Galileo slot1 fallback that udion intentionally does not use.
    let freq_pair = vrs_zdres_pair_mask(opt, obs);
    for i in 0..nf {
        let f = obs_frequency(obs, i);
        freq[i] = f;
        if i > 0 && (i & freq_pair) == 0 {
            continue;
        }
        /* fidelity: zdres_sat #479 — relative positioning masks each receiver
        side independently and uses the actual frequency index. */
        if mrtk_core::misc::testsnr(base, i, el, obs.snr[i], &opt.snrmask) {
            continue;
        }
        if obs.l[i] != 0.0 {
            y[i] = obs.l[i] * CLIGHT / f - r - dant[i];
        }
        if obs.p[i] != 0.0 {
            y[i + nf] = obs.p[i] - r - dant[i];
        }
    }
}

/// fidelity: seliflc — IFLC second frequency slot: L5 (slot 2) for Galileo when
/// opt.nf >= 3, L2 (slot 1) otherwise. NOTE upstream #676: the choice keys on
/// opt->nf, NOT NF(opt) which collapses to 1 under IONOOPT_IFLC.
pub fn seliflc(optnf: usize, sys: u8) -> usize {
    if optnf == 2 || sys != 8 {
        1
    } else {
        2
    } // 8 = SYS_GAL
}

/// fidelity: zdres_sat IFLC branch — iono-free linear combination residuals.
/// y[0] phase / y[1] code in metres; the ionosphere cancels in the combination.
/// lane scaffolding: full zdres integration arrives with the IFLC engine lane
/// (config-disabled deferral, AUDIT item 17) — this ports the combination
/// arithmetic bit-exactly for the upstream utest vectors.
#[allow(clippy::too_many_arguments)]
pub fn zdres_sat_iflc(
    r: f64,
    l1: f64,
    l2: f64,
    p1: f64,
    p2: f64,
    freq1: f64,
    freq2: f64,
    dant_if: f64,
) -> [f64; 2] {
    let mut y = [0.0f64; 2];
    if freq1 == 0.0 || freq2 == 0.0 {
        return y;
    }
    let c1 = freq1 * freq1 / (freq1 * freq1 - freq2 * freq2);
    let c2 = -freq2 * freq2 / (freq1 * freq1 - freq2 * freq2);
    if l1 != 0.0 && l2 != 0.0 {
        y[0] = c1 * l1 * CLIGHT / freq1 + c2 * l2 * CLIGHT / freq2 - r - dant_if;
    }
    if p1 != 0.0 && p2 != 0.0 {
        y[1] = c1 * p1 + c2 * p2 - r - dant_if;
    }
    y
}

/// UD residuals for one receiver. fidelity: zdres — geodist + clock + tropmapf always applied
#[allow(clippy::too_many_arguments)]
fn zdres(
    obs: &[&Obs],
    rs: &[f64],
    dts: &[f64],
    rr: &[f64; 3],
    y: &mut [f64],
    e: &mut [f64],
    azel: &mut [f64],
    freq: &mut [f64],
    base: usize,
    opt: &RtkOptions,
    pcv: Option<&mrtk_models::antenna::Pcv>,
) -> bool {
    let nf = active_nf(opt);
    let n = obs.len();
    for v in y.iter_mut().take(n * nf * 2) {
        *v = 0.0;
    }
    if rr.iter().map(|v| v * v).sum::<f64>().sqrt() <= 0.0 {
        return false;
    }
    let pos = ecef2pos(rr);
    for i in 0..n {
        let (mut r, ei) = geodist(&rs[i * 6..i * 6 + 3].try_into().unwrap(), rr);
        if r <= 0.0 {
            continue;
        }
        let (el, az) = satazel(&pos, &ei);
        if el < opt.elmin {
            continue;
        }
        azel[i * 2] = az[0];
        azel[i * 2 + 1] = el;
        for k in 0..3 {
            e[i * 3 + k] = ei[k];
        }
        r += -CLIGHT * dts[i * 2];
        let zazel = [0.0, 90.0f64.to_radians()];
        let zhd = tropmodel(&pos, &zazel, REL_HUMI);
        let mapel = [azel[i * 2], azel[i * 2 + 1]];
        r += tropmapf(obs[i].time, &pos, &mapel) * zhd;
        // fidelity: upstream receiver antenna phase center correction (antmodel)
        let mut dant = [0.0f64; NFREQ];
        if let Some(pc) = pcv {
            let full = mrtk_models::antenna::antmodel(
                pc,
                &[0.0; 3],
                &[azel[i * 2], azel[i * 2 + 1]],
                true,
            );
            // GPS L1/L2 map to antenna indices 0/1 (freq_num2ant_idx semantics)
            for k in 0..NFREQ {
                dant[k] = full.get(k).copied().unwrap_or(0.0);
            }
        }
        zdres_sat(
            base,
            r,
            obs[i],
            el,
            &dant,
            opt,
            &mut y[i * nf * 2..(i + 1) * nf * 2],
            &mut freq[i * nf..(i + 1) * nf],
        );
        if std::env::var("ZDDBG").is_ok() {
            static mut ZC: usize = 0;
            unsafe {
                let zc = *std::ptr::addr_of!(ZC);
                if zc == 600 || zc == 601 {
                    eprintln!(
                        "ZDDBG c{} sat={} el={:.1} L1={:.3} L2={:.3} P1={:.3}",
                        zc,
                        obs[i].sat,
                        el.to_degrees(),
                        y[i * nf * 2],
                        y[i * nf * 2 + usize::from(nf > 1)],
                        y[i * nf * 2 + nf]
                    );
                }
                if i == n - 1 {
                    ZC += 1;
                }
            }
        }
    }
    true
}

/// time interpolation of base-station residuals. fidelity: upstream intpres —
/// the previous reference epoch is static solver memory; it is refreshed only
/// on the first call or when the current reference is already at the rover
/// epoch. Interpolating does not refresh that memory.
fn intpres(
    time: mrtk_core::time::Gtime,
    obs: &[&Obs],
    nav: &Nav,
    rtk: &mut Rtk,
    y: &mut [f64],
) -> f64 {
    const DTTOL: f64 = 0.025;
    let nf = active_nf(&rtk.opt);
    let tt = time.timediff(&obs[0].time);
    if rtk.intpres_obsb.is_empty() || tt.abs() < DTTOL {
        rtk.intpres_obsb = obs.iter().map(|o| **o).collect();
        return tt;
    }
    let obsb = rtk.intpres_obsb.clone();
    let ttb = time.timediff(&obsb[0].time);
    if ttb.abs() > rtk.opt.maxtdiff * 2.0 || ttb == tt {
        return tt;
    }
    let obsb_refs: Vec<&Obs> = obsb.iter().collect();
    let satpos = satposs_rtk(time, &obsb_refs, nav);
    let n = obsb_refs.len();
    let mut rs = vec![0.0; n * 6];
    let mut dts = vec![0.0; n * 2];
    for (i, sp) in satpos.iter().enumerate() {
        if !sp.0 {
            continue;
        }
        rs[i * 6] = sp.1[0];
        rs[i * 6 + 1] = sp.1[1];
        rs[i * 6 + 2] = sp.1[2];
        dts[i * 2] = sp.2;
    }
    let mut yb = vec![0.0; n * nf * 2];
    let mut eb = vec![0.0; n * 3];
    let mut ab = vec![0.0; n * 2];
    let mut fb = vec![0.0; n * nf];
    if !zdres(
        &obsb_refs,
        &rs,
        &dts,
        &rtk.rb,
        &mut yb,
        &mut eb,
        &mut ab,
        &mut fb,
        1,
        &rtk.opt,
        rtk.pcv_base.as_ref(),
    ) {
        return tt;
    }
    for (i, cur) in obs.iter().enumerate() {
        let Some(j) = obsb.iter().position(|prev| prev.sat == cur.sat) else {
            continue;
        };
        for k in 0..nf * 2 {
            let pc = i * nf * 2 + k;
            let pb = j * nf * 2 + k;
            if y[pc] == 0.0 || yb[pb] == 0.0 {
                y[pc] = 0.0;
            } else {
                y[pc] = (ttb * y[pc] - tt * yb[pb]) / (ttb - tt);
            }
        }
    }
    if ttb.abs() > tt.abs() {
        ttb
    } else {
        tt
    }
}

/// compacting Joseph-form update returning the adaptive vd vd' matrix
fn filter_joseph_qp(
    x: &mut [f64],
    p: &mut [f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    n: usize,
    m: usize,
) -> Option<Vec<f64>> {
    // select active states: x!=0 && P_ii>0
    let mut ix = Vec::new();
    for i in 0..n {
        if x[i] != 0.0 && p[i + i * n] > 0.0 {
            ix.push(i);
        }
    }
    let k = ix.len();
    if k == 0 {
        return None;
    }
    // extract submatrices
    let mut xs = vec![0.0; k];
    let mut ps = vec![0.0; k * k];
    let mut hs = vec![0.0; k * m]; // col-major k x m
    for (a, &ii) in ix.iter().enumerate() {
        xs[a] = x[ii];
        for (b, &jj) in ix.iter().enumerate() {
            ps[a + b * k] = p[ii + jj * n];
        }
        for j in 0..m {
            hs[a + j * k] = h[ii + j * n];
        }
    }
    // F = P*H (k x m), Q = H'F + R
    let mut fm = vec![0.0; k * m];
    for j in 0..m {
        for a in 0..k {
            let mut acc = 0.0;
            for b in 0..k {
                acc += ps[a + b * k] * hs[b + j * k];
            }
            fm[a + j * k] = acc;
        }
    }
    let mut q = vec![0.0; m * m];
    for i in 0..m {
        for j in 0..m {
            let mut acc = r[i + j * m];
            for b in 0..k {
                acc += hs[b + i * k] * fm[b + j * k];
            }
            q[i + j * m] = acc;
        }
    }
    let mut qm = Mat::from_col_major(m, m, q);
    if mrtk_core::linalg::matinv(&mut qm).is_err() {
        return None;
    }
    // K = F Q^-1
    let mut km = vec![0.0; k * m];
    for j in 0..m {
        for a in 0..k {
            let mut acc = 0.0;
            for b in 0..m {
                acc += fm[a + b * k] * qm.get(b, j);
            }
            km[a + j * k] = acc;
        }
    }
    // xp = x + K v
    let mut xp = xs.clone();
    for a in 0..k {
        for j in 0..m {
            xp[a] += km[a + j * k] * v[j];
        }
    }
    // A = I - K H'
    let mut am = vec![0.0; k * k];
    for i in 0..k {
        for j in 0..k {
            let mut acc = if i == j { 1.0 } else { 0.0 };
            for b in 0..m {
                acc -= km[i + b * k] * hs[j + b * k];
            }
            am[i + j * k] = acc;
        }
    }
    // Pp = A P A' + K R K'
    let mut ap = vec![0.0; k * k];
    for i in 0..k {
        for j in 0..k {
            let mut acc = 0.0;
            for b in 0..k {
                acc += am[i + b * k] * ps[b + j * k];
            }
            ap[i + j * k] = acc;
        }
    }
    let mut pp = vec![0.0; k * k];
    for i in 0..k {
        for j in 0..k {
            let mut acc = 0.0;
            for b in 0..k {
                acc += ap[i + b * k] * am[j + b * k];
            }
            pp[i + j * k] = acc;
        }
    }
    // + K R K'
    for i in 0..k {
        for j in 0..k {
            let mut acc = 0.0;
            for a in 0..m {
                let mut inner = 0.0;
                for b in 0..m {
                    inner += r[a + b * m] * km[j + b * k];
                }
                acc += km[i + a * k] * inner;
            }
            pp[i + j * k] += acc;
        }
    }
    /* fidelity: adaptive filter process-noise estimate vd vd', where
     * vd=K*v in the compact active-state space (filter2_ mrtk_vrs.c). */
    let mut vd = vec![0.0; k];
    for a in 0..k {
        for j in 0..m {
            vd[a] += km[a + j * k] * v[j];
        }
    }
    let mut qproc = vec![0.0; n * n];
    for (a, &ii) in ix.iter().enumerate() {
        for (b, &jj) in ix.iter().enumerate() {
            qproc[ii + jj * n] = vd[a] * vd[b];
        }
    }
    // commit
    for (a, &ii) in ix.iter().enumerate() {
        x[ii] = xp[a];
        for (b, &jj) in ix.iter().enumerate() {
            p[ii + jj * n] = pp[a + b * k];
        }
    }
    Some(qproc)
}

/// fidelity: filter_ Joseph-form update (mrtk_mat.c:507-530)
pub fn filter_joseph(
    x: &mut [f64],
    p: &mut [f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    n: usize,
    m: usize,
) -> bool {
    filter_joseph_qp(x, p, h, v, r, n, m).is_some()
}

const FREQ1: f64 = 1.57542e9;
const FREQ2: f64 = 1.2276e9;
const LAM_CARR_L1: f64 = CLIGHT / FREQ1;
const LAM_CARR_L2: f64 = CLIGHT / FREQ2;

fn compact_innovation_covariance(
    x: &[f64],
    p: &[f64],
    h: &[f64],
    r: &[f64],
    n: usize,
    m: usize,
) -> Option<Vec<f64>> {
    let mut ix = Vec::new();
    for i in 0..n {
        if x[i] != 0.0 && p[i + i * n] > 0.0 {
            ix.push(i);
        }
    }
    let k = ix.len();
    if k == 0 {
        return None;
    }
    let mut ps = vec![0.0; k * k];
    let mut hs = vec![0.0; k * m];
    for (a, &ii) in ix.iter().enumerate() {
        for (b, &jj) in ix.iter().enumerate() {
            ps[a + b * k] = p[ii + jj * n];
        }
        for j in 0..m {
            hs[a + j * k] = h[ii + j * n];
        }
    }
    let mut fm = vec![0.0; k * m];
    for j in 0..m {
        for a in 0..k {
            let mut acc = 0.0;
            for b in 0..k {
                acc += ps[a + b * k] * hs[b + j * k];
            }
            fm[a + j * k] = acc;
        }
    }
    let mut q = vec![0.0; m * m];
    for i in 0..m {
        for j in 0..m {
            let mut acc = r[i + j * m];
            for b in 0..k {
                acc += hs[b + i * k] * fm[b + j * k];
            }
            q[i + j * m] = acc;
        }
    }
    Some(q)
}

/// fidelity: upstream VRS residual_test — cross-frequency dispersive and
/// non-dispersive validation, individual normalized-residual rejection, and the
/// carrier chi-square statistic. Returns accepted row indices and vrs_chisq.
fn residual_test(rtk: &mut Rtk, vflg: &[u32], v: &[f64], q: &[f64], m: usize) -> (Vec<usize>, f64) {
    // fidelity: upstream VRS residual_test uses raw opt.nf rather than NF(opt).
    let nf = configured_nf(&rtk.opt);
    let inno = rtk.opt.maxinno_ext;
    let mut resc = vec![0.0; MAXSAT * nf];
    let mut resp = vec![0.0; MAXSAT * nf];
    let mut cnt2 = 0usize;
    for i in 0..m {
        let sat2 = ((vflg[i] >> 8) & 0xff) as usize;
        let ty = ((vflg[i] >> 4) & 0xf) as usize;
        let freq = (vflg[i] & 0xf) as usize;
        if ty == 0 && sat2 > 0 && sat2 <= MAXSAT && freq < nf {
            resc[(sat2 - 1) * nf + freq] = v[i];
            resp[(sat2 - 1) * nf + freq] = q[i + i * m];
            cnt2 += 1;
        }
    }

    for sat in 0..MAXSAT {
        for k in 1..nf {
            let qi = 0usize;
            let qj = k;
            if resp[sat * nf + qi] == 0.0 || resp[sat * nf + qj] == 0.0 {
                continue;
            }
            let lam = [LAM_CARR_L1, LAM_CARR_L2, CLIGHT / 1.17645e9];
            let gamma = (lam[qj] / lam[qi]).powi(2);
            let vvf = FREQ1 / FREQ2 * (resc[sat * nf + qi] - resc[sat * nf + qj]) / (1.0 - gamma);
            let vv0 = (gamma * resc[sat * nf + qi] - resc[sat * nf + qj]) / (gamma - 1.0);
            let sig2 = resp[sat * nf + qi].max(resp[sat * nf + qj]);
            if inno[1] > 0.0 && vvf * vvf > inno[1] * inno[1] * sig2 {
                rtk.ssat[sat].vsat[qi] = 0;
                rtk.ssat[sat].vsat[qj] = 0;
                rtk.ssat[sat].rejc[qi] = rtk.ssat[sat].rejc[qi].saturating_add(1);
                rtk.ssat[sat].rejc[qj] = rtk.ssat[sat].rejc[qj].saturating_add(1);
                continue;
            }
            if inno[2] > 0.0 && vv0 * vv0 > inno[2] * inno[2] * sig2 {
                rtk.ssat[sat].vsat[qi] = 0;
                rtk.ssat[sat].vsat[qj] = 0;
                rtk.ssat[sat].rejc[qi] = rtk.ssat[sat].rejc[qi].saturating_add(1);
                rtk.ssat[sat].rejc[qj] = rtk.ssat[sat].rejc[qj].saturating_add(1);
            }
        }
    }

    let mut iv = Vec::new();
    let mut vv = 0.0;
    let mut cnt = 0usize;
    for i in 0..m {
        let sat2 = ((vflg[i] >> 8) & 0xff) as usize;
        let ty = ((vflg[i] >> 4) & 0xf) as usize;
        let freq = (vflg[i] & 0xf) as usize;
        let qii = q[i + i * m];
        if qii == 0.0 || inno[0] == 0.0 || v[i] * v[i] < qii * inno[0] * inno[0] {
            if ty == 0 {
                if sat2 == 0 || sat2 > MAXSAT || freq >= nf || rtk.ssat[sat2 - 1].vsat[freq] == 0 {
                    continue;
                }
                vv += v[i] * v[i] / qii;
                cnt += 1;
            }
            iv.push(i);
        } else if ty == 0 && sat2 > 0 && sat2 <= MAXSAT && freq < nf {
            rtk.ssat[sat2 - 1].vsat[freq] = 0;
        }
    }

    let np = if rtk.opt.dynamics { 9 } else { 3 };
    let chi = if cnt > np {
        vv / CHISQR[(cnt - np - 1).min(99)]
    } else if cnt2 > 0 && (cnt as f64 / cnt2 as f64) < 0.5 {
        100.0
    } else {
        0.0
    };
    (iv, chi)
}

fn select_filter_rows(
    h: &[f64],
    v: &[f64],
    r: &[f64],
    rows: &[usize],
    n: usize,
    m: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let k = rows.len();
    let mut hh = vec![0.0; n * k];
    let mut vv = vec![0.0; k];
    let mut rr = vec![0.0; k * k];
    for (a, &ia) in rows.iter().enumerate() {
        vv[a] = v[ia];
        for state in 0..n {
            hh[state + a * n] = h[state + ia * n];
        }
        for (b, &ib) in rows.iter().enumerate() {
            rr[a + b * k] = r[ia + ib * m];
        }
    }
    (hh, vv, rr)
}

/// fidelity: upstream VRS filter2 stage0 measurement update. Rows rejected by
/// residual_test are removed before the Joseph update. Returns the postfit chi
/// statistic produced by the same residual pass.
fn filter2_update(
    rtk: &mut Rtk,
    x: &mut [f64],
    p: &mut [f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    n: usize,
    m: usize,
    vflg: &[u32],
) -> Option<(f64, Vec<f64>)> {
    let q = compact_innovation_covariance(x, p, h, r, n, m)?;
    let (rows, chi) = residual_test(rtk, vflg, v, &q, m);
    if rows.is_empty() {
        return None;
    }
    let (hh, vv, rr) = select_filter_rows(h, v, r, &rows, n, m);
    filter_joseph_qp(x, p, &hh, &vv, &rr, n, rows.len()).map(|qproc| (chi, qproc))
}

/// fidelity: upstream VRS filter2 validation stages (flg>0): run residual_test
/// against the innovation covariance but do not update the state.
fn filter2_validate(
    rtk: &mut Rtk,
    x: &[f64],
    p: &[f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    n: usize,
    m: usize,
    vflg: &[u32],
) -> Option<f64> {
    let q = compact_innovation_covariance(x, p, h, r, n, m)?;
    let (_rows, chi) = residual_test(rtk, vflg, v, &q, m);
    Some(chi)
}

/// fidelity: upstream relposvrs adaptive process-noise smoothing. Qp is the
/// vd vd' matrix emitted by the stage-0 filter; entries are zero when the
/// measurement update failed or a state was inactive.
fn update_adaptive_process_noise(rtk: &mut Rtk, input_rover: &[&Obs], qproc: &[f64]) {
    if rtk.opt.iono_adaptive {
        for obs in input_rover {
            let j = ii(obs.sat);
            rtk.q[j + j * NX] = rtk.opt.forgetion * rtk.q[j + j * NX]
                + (1.0 - rtk.opt.forgetion)
                    * rtk.opt.afgainion
                    * rtk.opt.afgainion
                    * qproc[j + j * NX];
        }
    }
    if rtk.opt.prnadpt {
        let np = if rtk.opt.dynamics { 9 } else { 3 };
        for i in 0..np {
            for j in 0..np {
                rtk.q[i + j * NX] = rtk.opt.forgetpva * rtk.q[i + j * NX]
                    + (1.0 - rtk.opt.forgetpva)
                        * rtk.opt.afgainpva
                        * rtk.opt.afgainpva
                        * qproc[i + j * NX];
            }
        }
    }
}

// ---------- epoch processing chain ----------

/// satellite positions for the merged obs array. fidelity: upstream satposs —
/// transmission time comes from each observation's own time/pseudorange, while
/// ephemeris/clock selection uses the rover epoch `teph`; the pseudorange scan
/// covers the upstream NFREQ=5 primary slots rather than only slot0.
fn satposs_rtk(
    teph: mrtk_core::time::Gtime,
    obs: &[&Obs],
    nav: &Nav,
) -> Vec<(bool, [f64; 3], f64, f64)> {
    obs.iter()
        .map(|o| {
            let Some(eph) = nav.eph_for(o.sat, teph) else {
                return (false, [0.0; 3], 0.0, 0.0);
            };
            let p = o.p[..5].iter().copied().find(|&p| p != 0.0).unwrap_or(0.0);
            if p == 0.0 {
                return (false, [0.0; 3], 0.0, 0.0);
            }
            let mut t = o.time.timeadd(-p / CLIGHT);
            let Some(dt) = mrtk_nav::ephclk::ephclk_with(t, eph) else {
                return (false, [0.0; 3], 0.0, 0.0);
            };
            t = t.timeadd(-dt);
            let sp = satpos_eph(t, eph);
            (true, sp.rs, sp.dts, sp.var)
        })
        .collect()
}

/// sdobs: single-difference observable. fidelity: sdobs — rover minus base in cycles/metres
fn sdobs(rover: &Obs, base: &Obs, k: usize) -> f64 {
    let nf = NFREQ;
    if k < nf {
        // phase in cycles
        let lu = rover.l[k];
        let lb = base.l[k];
        if lu == 0.0 || lb == 0.0 {
            0.0
        } else {
            lu - lb
        }
    } else {
        let pu = rover.p[k - nf];
        let pb = base.p[k - nf];
        if pu == 0.0 || pb == 0.0 {
            0.0
        } else {
            pu - pb
        }
    }
}

/// upstream clas_osr_selfreqpair. The returned bits select secondary slots:
/// bit0 selects slot1 and bit1 selects slot2; L1 is always eligible. Galileo
/// prefers E5a in slot2, while GPS/QZSS follow posopt[10]/posopt[12].
fn vrs_selfreqpair(opt: &RtkOptions, obs: &Obs) -> usize {
    const POSL1: i32 = 1;
    const POSL1L2: i32 = 2;
    const POSL1L5: i32 = 3;
    const POSL1L2L5: i32 = 4;
    const POSL1L5_L2: i32 = 5;

    let sysc = sysbit_for_sat(obs.sat);
    if sysc == 0x08 {
        return if obs.l[2] != 0.0 || obs.p[2] != 0.0 {
            2
        } else {
            0
        };
    }
    let optf = if sysc == 0x01 {
        opt.posopt[10]
    } else if sysc == 0x10 {
        opt.posopt[12]
    } else {
        0
    };
    if optf == POSL1 {
        return 0;
    }
    if optf == POSL1L2L5 {
        return 1 + 2;
    }
    if optf == POSL1L5 {
        return 2;
    }
    if optf == POSL1L5_L2 && obs.l[2] != 0.0 && obs.p[2] != 0.0 {
        return 2;
    }
    if optf == POSL1L2 {
        return if obs.l[1] != 0.0 || obs.p[1] != 0.0 {
            1
        } else {
            0
        };
    }
    1
}

/// zdres_sat pair mask. fidelity: upstream mrtk_vrs adds one deviation after
/// clas_osr_selfreqpair — when Galileo has no slot2 observation, a slot1
/// observation is still consumed as the secondary frequency. udion does not
/// use this fallback.
fn vrs_zdres_pair_mask(opt: &RtkOptions, obs: &Obs) -> usize {
    let pair = vrs_selfreqpair(opt, obs);
    if pair == 0 && sysbit_for_sat(obs.sat) == 0x08 && (obs.l[1] != 0.0 || obs.p[1] != 0.0) {
        1
    } else {
        pair
    }
}

/// temporal update of ionospheric parameters. fidelity: VRS udion — live
/// states are outage-reset only for pair-eligible frequencies of satellites
/// observed this epoch, new states initialize at 1e-6/std[1]^2, and adaptive
/// process noise is elevation-scaled then clamped in rtk.Q.
fn udion_vrs(rtk: &mut Rtk, tt: f64, rover: &[&Obs]) {
    let cnf = configured_nf(&rtk.opt);
    for sat in 1..=MAXSAT as i32 {
        let j = ii(sat);
        if rtk.x[j] == 0.0 {
            continue;
        }
        let Some(obs) = rover.iter().copied().find(|obs| obs.sat == sat) else {
            continue;
        };
        let pair = vrs_selfreqpair(&rtk.opt, obs);
        for f in 0..cnf {
            if f > 0 && (f & pair) == 0 {
                continue;
            }
            if rtk.ssat[sat as usize - 1].outc[f] > rtk.opt.maxout {
                rtk.x[j] = 0.0;
                break;
            }
        }
    }
    for obs in rover {
        let j = ii(obs.sat);
        if rtk.x[j] == 0.0 {
            initx(
                &mut rtk.x,
                &mut rtk.p,
                1e-6,
                rtk.opt.std[1] * rtk.opt.std[1],
                j,
            );
            rtk.q[j + j * NX] = 0.0;
            continue;
        }
        let el = rtk.ssat[obs.sat as usize - 1].azel[1];
        let fact = el.cos();
        let nominal = rtk.opt.prn[1] * fact;
        let nominal = nominal * nominal;
        let qi = if rtk.opt.iono_adaptive {
            let qj = j + j * NX;
            if rtk.q[qj] == 0.0 {
                rtk.q[qj] = nominal;
            } else {
                let qmax = rtk.opt.prnionomax * rtk.opt.prnionomax;
                let qmin = rtk.opt.prn[1] * rtk.opt.prn[1];
                rtk.q[qj] = rtk.q[qj].clamp(qmin, qmax);
            }
            rtk.q[qj]
        } else {
            rtk.q[j + j * NX] = nominal;
            nominal
        };
        rtk.p[j + j * NX] += qi * tt.abs();
    }
}

/// rover-only geometry-free L1-L2 phase. fidelity: VRS gfmeasL1L2.
fn gfmeas_l1l2_rover(obs: &Obs) -> f64 {
    let f1 = obs_frequency(obs, 0);
    let f2 = obs_frequency(obs, 1);
    if f1 <= 0.0 || f2 <= 0.0 || obs.l[0] == 0.0 || obs.l[1] == 0.0 {
        return 0.0;
    }
    obs.l[0] * CLIGHT / f1 - obs.l[1] * CLIGHT / f2
}

/// rover-only geometry-free L1-L5 phase. fidelity: VRS gfmeasL1L5.
fn gfmeas_l1l5_rover(obs: &Obs) -> f64 {
    let f1 = obs_frequency(obs, 0);
    let f5 = obs_frequency(obs, 2);
    if f1 <= 0.0 || f5 <= 0.0 || obs.l[0] == 0.0 || obs.l[2] == 0.0 {
        return 0.0;
    }
    obs.l[0] * CLIGHT / f1 - obs.l[2] * CLIGHT / f5
}

/// loss-of-lock slip detection for the rover-only VRS lane. fidelity:
/// detslp_ll — forward runs use the current LLI_SLIP/LLI_HALFC bits, while a
/// backward run crosses the jump one epoch later and therefore reuses the
/// previous low-bit LLI slip bit with the current half-cycle bit.
fn detslp_ll_vrs(rtk: &mut Rtk, rover: &[&Obs], signed_tt: f64) {
    let cnf = configured_nf(&rtk.opt);
    for obs in rover {
        let si = obs.sat as usize - 1;
        for k in 0..cnf {
            if obs.l[k] == 0.0 {
                continue;
            }
            let cur = obs.lli[k] & 3;
            let mut trig = cur;
            if signed_tt < 0.0 {
                trig = (rtk.ssat[si].slip[k] & 1) | (cur & 2);
            }
            rtk.ssat[si].slip[k] = (rtk.ssat[si].slip[k] & !3) | cur;
            if trig != 0 {
                rtk.ssat[si].slip[k] |= 1;
            }
        }
    }
}

/// geometry-free slip detection for the rover-only VRS lane. fidelity:
/// detslp_gf — L1-L2 is always probed; L1-L5 is probed in the three-frequency
/// lane and stores its memory in ssat.gf[1].
fn detslp_gf_vrs(rtk: &mut Rtk, rover: &[&Obs]) {
    if rtk.opt.thresslip == 0.0 {
        return;
    }
    for obs in rover {
        let g1 = gfmeas_l1l2_rover(obs);
        if g1 != 0.0 {
            let si = obs.sat as usize - 1;
            let g0 = rtk.ssat[si].gf[0];
            rtk.ssat[si].gf[0] = g1;
            if g0 != 0.0 && (g1 - g0).abs() > rtk.opt.thresslip {
                rtk.ssat[si].slip[0] |= 1;
                rtk.ssat[si].slip[1] |= 1;
            }
        }
    }
    if configured_nf(&rtk.opt) <= 2 {
        return;
    }
    for obs in rover {
        let g1 = gfmeas_l1l5_rover(obs);
        if g1 != 0.0 {
            let si = obs.sat as usize - 1;
            let g0 = rtk.ssat[si].gf[1];
            rtk.ssat[si].gf[1] = g1;
            if g0 != 0.0 && (g1 - g0).abs() > rtk.opt.thresslip {
                rtk.ssat[si].slip[0] |= 1;
                rtk.ssat[si].slip[2] |= 1;
            }
        }
    }
}

/// fidelity: VRS udbias_ppp. Unlike conventional RTK this consumes rover-only
/// undifferenced phase/code, preserves no receiver-side base bias, does not
/// adjust existing states by the phase-code offset, and initializes new states
/// after subtracting com_bias. These differences are intentional upstream
/// virtual-reference semantics, not a simplification.
fn udbias_vrs(rtk: &mut Rtk, tt: f64, rover: &[&Obs]) {
    let cnf = configured_nf(&rtk.opt);
    let nf = active_nf(&rtk.opt);
    for ssat in rtk.ssat.iter_mut() {
        for k in 0..cnf {
            ssat.slip[k] &= 0xFC;
            ssat.pbreset[k] = 0;
        }
    }
    detslp_ll_vrs(rtk, rover, tt);
    detslp_gf_vrs(rtk, rover);
    for k in 0..nf {
        for i in 1..=MAXSAT {
            rtk.ssat[i - 1].outc[k] += 1;
            let reset = rtk.ssat[i - 1].outc[k] > rtk.opt.maxout;
            let j = ib(i as i32, k);
            if (rtk.opt.modear == 2 || reset) && rtk.x[j] != 0.0 {
                initx(&mut rtk.x, &mut rtk.p, 0.0, 0.0, j);
            }
            if rtk.opt.modear != 2 && reset {
                rtk.ssat[i - 1].lock[k] = -rtk.opt.minlock;
            }
        }
        for obs in rover {
            let si = obs.sat as usize - 1;
            let j = ib(obs.sat, k);
            rtk.p[j + j * NX] += rtk.opt.prn[0] * rtk.opt.prn[0] * tt.abs();
            let slip = rtk.ssat[si].slip[k];
            if rtk.opt.modear == 2 || (slip & 1) == 0 {
                continue;
            }
            rtk.x[j] = 0.0;
            rtk.ssat[si].lock[k] = -rtk.opt.minlock;
        }
        let mut biasm = vec![0.0; rover.len()];
        let mut offset = 0.0;
        let mut n = 0usize;
        for (i, obs) in rover.iter().enumerate() {
            let freq = obs_frequency(obs, k);
            if freq <= 0.0 || obs.l[k] == 0.0 || obs.p[k] == 0.0 {
                continue;
            }
            let lam = CLIGHT / freq;
            biasm[i] = obs.l[k] * lam - obs.p[k];
            let j = ib(obs.sat, k);
            if rtk.x[j] != 0.0 {
                offset += biasm[i] - rtk.x[j] * lam;
                n += 1;
            }
        }
        rtk.com_bias = if n > 0 { offset / n as f64 } else { 0.0 };
        for (i, obs) in rover.iter().enumerate() {
            let j = ib(obs.sat, k);
            if biasm[i] == 0.0 || rtk.x[j] != 0.0 {
                continue;
            }
            let lam = CLIGHT / obs_frequency(obs, k);
            initx(
                &mut rtk.x,
                &mut rtk.p,
                (biasm[i] - rtk.com_bias) / lam,
                rtk.opt.std[0] * rtk.opt.std[0],
                j,
            );
            let si = obs.sat as usize - 1;
            rtk.ssat[si].lock[k] = -rtk.opt.minlock;
            rtk.ssat[si].pbreset[k] = 1;
        }
    }
}

/// fidelity: udbias (non-IFLC, GPS-only subset) — slip detection, bias init/reset
fn udbias(
    rtk: &mut Rtk,
    tt: f64,
    rover: &[&Obs],
    base: &[&Obs],
    sat: &[i32],
    iu: &[usize],
    ir: &[usize],
    ns: usize,
) {
    let cnf = configured_nf(&rtk.opt);
    let nf = active_nf(&rtk.opt);
    // clear slip flags for common sats
    for i in 0..ns {
        for k in 0..cnf {
            rtk.ssat[sat[i] as usize - 1].slip[k] &= 0xFC;
        }
    }
    detslp_dop(rtk, rover, iu, 1);
    detslp_dop(rtk, base, ir, 2);
    // LLI slip detection — fidelity: detslp_ll bit-level state machine.
    // rover pass (rcv=1) then base pass (rcv=2). pt/ph memory is saved for all
    // input observations in the relpos epoch-end epilogue, matching upstream
    // dropout and stat=SOLQ_NONE semantics.
    for i in 0..ns {
        let si = sat[i] as usize - 1;
        detslp_code(rtk, rover[iu[i]], 1);
        detslp_code(rtk, base[ir[i]], 2);
        for k in 0..cnf {
            if rover[iu[i]].l[k] != 0.0 {
                let tsec = rover[iu[i]].time.sec as f64 + rover[iu[i]].time.frac;
                let (byte, half) = crate::detslp_ll::detslp_ll(
                    rtk.ssat[si].slip[k],
                    rtk.ssat[si].half[k],
                    rtk.ssat[si].pt[0][k],
                    rover[iu[i]].lli[k],
                    tsec,
                    tt,
                    1,
                );
                rtk.ssat[si].slip[k] = byte;
                rtk.ssat[si].half[k] = half;
            }
            if base[ir[i]].l[k] != 0.0 {
                let tsec = base[ir[i]].time.sec as f64 + base[ir[i]].time.frac;
                let (byte, half) = crate::detslp_ll::detslp_ll(
                    rtk.ssat[si].slip[k],
                    rtk.ssat[si].half[k],
                    rtk.ssat[si].pt[1][k],
                    base[ir[i]].lli[k],
                    tsec,
                    tt,
                    2,
                );
                rtk.ssat[si].slip[k] = byte;
                rtk.ssat[si].half[k] = half;
            }
        }
    }
    // geometry-free slip detection uses the rover/base single difference.
    for i in 0..ns {
        detslp_gf(rtk, rover[iu[i]], base[ir[i]], sat[i]);
    }
    // fidelity: udion (mrtk_vrs.c:533-588) — per-satellite ionosphere state
    // lifecycle: init 1e-6/std[1]^2 on first observation, elevation-scaled
    // process noise prn[1]*cos(el), adaptive clamp at prnionomax, outage reset
    if rtk.opt.iono_est {
        // fidelity: upstream vrs udpos iono decay (mrtk_vrs.c:362-441) — the
        // Gauss-Markov AR(1) factor ki=exp(-|tt|/beta) damps every live iono
        // state toward zero and scales its covariance row/column each epoch.
        // unobservable states (single-band satellites) random-walk away without
        // it — the sf-ppp-rtk.md capability condition
        let ki = if rtk.opt.beta > 0.0 {
            (-tt.abs() / rtk.opt.beta).exp()
        } else {
            1.0
        };
        if ki < 1.0 {
            for s in 1..=MAXSAT as i32 {
                let j = ii(s);
                if rtk.x[j] == 0.0 {
                    continue;
                }
                rtk.x[j] *= ki;
                for c in 0..NX {
                    rtk.p[j + c * NX] *= ki;
                    rtk.p[c + j * NX] *= ki;
                }
            }
        }
        for s in 1..=MAXSAT as i32 {
            let j = ii(s);
            if rtk.x[j] == 0.0 {
                continue;
            }
            let observed = (0..ns).any(|k| sat[k] == s);
            if !observed {
                continue;
            }
            for f in 0..nf {
                if rtk.ssat[s as usize - 1].outc[f] > rtk.opt.maxout {
                    rtk.x[j] = 0.0;
                    break;
                }
            }
        }
        for i in 0..ns {
            let j = ii(sat[i]);
            if rtk.x[j] == 0.0 {
                initx(
                    &mut rtk.x,
                    &mut rtk.p,
                    1e-6,
                    rtk.opt.std[1] * rtk.opt.std[1],
                    j,
                );
            } else {
                let el = rtk.ssat[sat[i] as usize - 1].azel[1];
                let fact = el.cos();
                let nominal = rtk.opt.prn[1] * fact;
                let nominal = nominal * nominal;
                let qi = if rtk.opt.iono_adaptive {
                    let qj = j + j * NX;
                    if rtk.q[qj] == 0.0 {
                        rtk.q[qj] = nominal;
                    } else {
                        let qmax = rtk.opt.prnionomax * rtk.opt.prnionomax;
                        let qmin = rtk.opt.prn[1] * rtk.opt.prn[1];
                        rtk.q[qj] = rtk.q[qj].clamp(qmin, qmax);
                    }
                    rtk.q[qj]
                } else {
                    rtk.q[j + j * NX] = nominal;
                    nominal
                };
                rtk.p[j + j * NX] += qi * tt.abs();
            }
        }
    }
    for k in 0..nf {
        // outage/reset logic
        for i in 1..=MAXSAT {
            rtk.ssat[i - 1].outc[k] += 1;
            let reset = rtk.ssat[i - 1].outc[k] > rtk.opt.maxout;
            if rtk.opt.modear == 2 && rtk.x[ib(i as i32, k)] != 0.0 {
                initx(&mut rtk.x, &mut rtk.p, 0.0, 0.0, ib(i as i32, k));
            } else if reset && rtk.x[ib(i as i32, k)] != 0.0 {
                initx(&mut rtk.x, &mut rtk.p, 0.0, 0.0, ib(i as i32, k));
                rtk.ssat[i - 1].outc[k] = 0;
            }
            if rtk.opt.modear != 2 && reset {
                rtk.ssat[i - 1].lock[k] = -rtk.opt.minlock;
            }
        }
        // process noise + slip reset
        for i in 0..ns {
            let j = ib(sat[i], k);
            rtk.p[j + j * NX] += rtk.opt.prn[0] * rtk.opt.prn[0] * tt.abs();
            let slip = rtk.ssat[sat[i] as usize - 1].slip[k];
            let rejc = rtk.ssat[sat[i] as usize - 1].rejc[k];
            if rtk.opt.modear == 2 || ((slip & 1) == 0 && rejc < 2) {
                continue;
            }
            rtk.x[j] = 0.0;
            rtk.ssat[sat[i] as usize - 1].rejc[k] = 0;
            rtk.ssat[sat[i] as usize - 1].lock[k] = -rtk.opt.minlock;
        }
        // approximate bias from phase-code
        let mut bias = vec![0.0f64; ns];
        let mut offset = 0.0;
        let mut jn = 0;
        for i in 0..ns {
            let cp = sdobs(rover[iu[i]], base[ir[i]], k);
            let pr = sdobs(rover[iu[i]], base[ir[i]], k + NFREQ);
            let freqi = obs_frequency(rover[iu[i]], k);
            if cp != 0.0 && pr != 0.0 {
                bias[i] = cp - pr * freqi / CLIGHT;
            }
            if rtk.x[ib(sat[i], k)] != 0.0 {
                offset += bias[i] - rtk.x[ib(sat[i], k)];
                jn += 1;
            }
        }
        // phase-code coherency offset
        if jn > 0 {
            for i in 1..=MAXSAT {
                if rtk.x[ib(i as i32, k)] != 0.0 {
                    rtk.x[ib(i as i32, k)] += offset / jn as f64;
                }
            }
        }
        // initialize new biases
        for i in 0..ns {
            if bias[i] == 0.0 || rtk.x[ib(sat[i], k)] != 0.0 {
                continue;
            }
            initx(
                &mut rtk.x,
                &mut rtk.p,
                bias[i],
                rtk.opt.std[0] * rtk.opt.std[0],
                ib(sat[i], k),
            );
            // fidelity: VRS upstream marks every newly initialized phase bias
            // as not yet locked for minlock epochs; conventional RTK does not.
            if rtk.opt.mode == 12 {
                rtk.ssat[sat[i] as usize - 1].lock[k] = -rtk.opt.minlock;
            }
        }
    }
}

/// save carrier-phase memory for every input observation when relpos reaches
/// its epoch-end epilogue. fidelity: relpos pt/ph update — unpaired and
/// currently unsupported-lane observations are included, and stat=SOLQ_NONE
/// after udbias does not suppress the update. Earlier exits (initial base
/// residual failure or no common satellite) leave the previous memory untouched.
fn save_phase_memory(rtk: &mut Rtk, rover: &[&Obs], base: &[&Obs]) {
    let nf = active_nf(&rtk.opt);
    for (obs, rcv) in rover
        .iter()
        .map(|o| (*o, 0usize))
        .chain(base.iter().map(|o| (*o, 1usize)))
    {
        let sat = obs.sat as usize - 1;
        let tsec = obs.time.sec as f64 + obs.time.frac;
        for f in 0..nf {
            if obs.l[f] == 0.0 {
                continue;
            }
            rtk.ssat[sat].pt[rcv][f] = tsec;
            rtk.ssat[sat].ph[rcv][f] = obs.l[f];
        }
    }
}

/// detect cycle slip by Doppler/carrier-rate disagreement. fidelity:
/// detslp_dop — remove the mean valid difference as the common receiver-clock
/// jump before comparing each satellite with thresdop.
fn detslp_dop(rtk: &mut Rtk, obs: &[&Obs], ix: &[usize], rcv: usize) {
    let cnf = configured_nf(&rtk.opt);
    if rtk.opt.thresdop <= 0.0 {
        return;
    }
    let ns = ix.len();
    let mut dopdif = vec![[0.0f64; NFREQ]; ns];
    let mut mean_dop = 0.0;
    let mut ndop = 0usize;
    for (i, &ii) in ix.iter().enumerate() {
        let sat = obs[ii].sat as usize - 1;
        let tsec = obs[ii].time.sec as f64 + obs[ii].time.frac;
        for f in 0..cnf {
            if obs[ii].l[f] == 0.0 || obs[ii].d[f] == 0.0 || rtk.ssat[sat].ph[rcv - 1][f] == 0.0 {
                continue;
            }
            let dt = tsec - rtk.ssat[sat].pt[rcv - 1][f];
            if dt.abs() < crate::detslp_ll::DTTOL {
                continue;
            }
            let dph = (obs[ii].l[f] - rtk.ssat[sat].ph[rcv - 1][f]) / dt;
            let dpt = -obs[ii].d[f];
            dopdif[i][f] = dph - dpt;
            if dopdif[i][f].abs() < 3.0 * rtk.opt.thresdop {
                mean_dop += dopdif[i][f];
                ndop += 1;
            }
        }
    }
    if ndop == 0 {
        return;
    }
    mean_dop /= ndop as f64;
    for (i, &ii) in ix.iter().enumerate() {
        let sat = obs[ii].sat as usize - 1;
        for f in 0..cnf {
            if dopdif[i][f] != 0.0 && (dopdif[i][f] - mean_dop).abs() > rtk.opt.thresdop {
                rtk.ssat[sat].slip[f] |= 1;
            }
        }
    }
}

/// detect cycle slip by observation-code change. fidelity: detslp_code —
/// a nonzero code seeds/updates per-receiver memory; changing an already
/// tracked code marks a slip, while a missing code leaves memory untouched.
fn detslp_code(rtk: &mut Rtk, obs: &Obs, rcv: usize) {
    let idx = obs.sat as usize - 1;
    for f in 0..configured_nf(&rtk.opt) {
        let code = obs.code[f];
        if code == 0 {
            continue;
        }
        let prev = rtk.ssat[idx].codeprev[f][rcv - 1];
        if code != prev {
            rtk.ssat[idx].codeprev[f][rcv - 1] = code;
            if prev != 0 {
                rtk.ssat[idx].slip[f] |= 1;
            }
        }
    }
}

/// geometry-free observables in meters. fidelity: gfobs — frequencies are
/// resolved from the rover observation code through the same obsdef table used
/// by zdres. Complete upstream sigplan/nav GLONASS dispatch remains outside
/// the current GPS/QZSS lane.
fn gfobs(rover: &Obs, base: &Obs, k: usize) -> f64 {
    if k == 0 || k >= NFREQ {
        return 0.0;
    }
    let sys: u32 = if (1..=32).contains(&rover.sat) {
        0x01 // SYS_GPS
    } else if (96..=105).contains(&rover.sat) {
        0x10 // SYS_QZS
    } else {
        0x01
    };
    // fidelity: upstream sat2freq of the rover observation code. The
    // RINEX-facing representation packs the two suffix characters; its first
    // digit is the same frequency digit upstream derives through obscodes[].
    // GLONASS fcn threading still belongs to the incomplete multi-GNSS lane;
    // fcn=0 is exact for the currently indexed GPS/QZSS satellites.
    let freq_num = |code16: u16| {
        if code16 == 0 {
            0
        } else {
            ((code16 >> 8) as u8 as char).to_digit(10).unwrap_or(0) as i32
        }
    };
    let freq1 = mrtk_io::sigplan::freq_num2freq(sys, freq_num(rover.code[0]), 0, None);
    let freq2 = mrtk_io::sigplan::freq_num2freq(sys, freq_num(rover.code[k]), 0, None);
    let l1 = sdobs(rover, base, 0);
    let l2 = sdobs(rover, base, k);
    if freq1 == 0.0 || freq2 == 0.0 || l1 == 0.0 || l2 == 0.0 {
        return 0.0;
    }
    l1 * mrtk_io::sigplan::CLIGHT / freq1 - l2 * mrtk_io::sigplan::CLIGHT / freq2
}

/// geometry-free cycle-slip detection. fidelity: detslp_gf — compare the
/// rover/base single-difference GF phase with its previous epoch, skip when a
/// slip is already flagged on any frequency, and mark both compared slots.
fn detslp_gf(rtk: &mut Rtk, rover: &Obs, base: &Obs, sat: i32) {
    if rtk.opt.thresslip == 0.0 {
        return;
    }
    let idx = sat as usize - 1;
    let cnf = configured_nf(&rtk.opt);
    for k in 0..cnf {
        if rtk.ssat[idx].slip[k] & 1 != 0 {
            return;
        }
    }
    for k in 1..cnf {
        let g1 = gfobs(rover, base, k);
        if g1 == 0.0 {
            continue;
        }
        let g0 = rtk.ssat[idx].gf[k - 1];
        rtk.ssat[idx].gf[k - 1] = g1;
        if g0 != 0.0 && (g1 - g0).abs() > rtk.opt.thresslip {
            rtk.ssat[idx].slip[0] |= 1;
            rtk.ssat[idx].slip[k] |= 1;
        }
    }
}

fn test_sysbit(sys: u8, group: usize) -> bool {
    // fidelity: upstream test_sys — m=0 GPS/SBS, 1 GLO, 2 GAL, 3 BDS, 4 QZS, 5 IRN.
    match sys {
        1 | 2 => group == 0,
        4 => group == 1,
        8 => group == 2,
        32 => group == 3,
        16 => group == 4,
        64 => group == 5,
        _ => false,
    }
}

type DdresRows = (Vec<f64>, Vec<f64>, Vec<f64>, usize, Vec<usize>, Vec<u32>);
type RefSatMap = Vec<(usize, usize, i32)>;

/// fidelity: ddres — DD measurement rows, noise covariance, outlier rejection
/// for the currently indexed GPS/QZSS lane
#[allow(clippy::too_many_arguments)]
pub fn ddres_x(
    rtk: &mut Rtk,
    rover: &[&Obs],
    base: &[&Obs],
    dt: f64,
    xin: &[f64],
    pmat: Option<&[f64]>,
    y: &[f64],
    e: &[f64],
    azel: &[f64],
    freq: &[f64],
    sat: &[i32],
    iu: &[usize],
    ir: &[usize],
    ns: usize,
) -> DdresRows {
    ddres_x_impl(
        rtk,
        rover,
        base,
        dt,
        xin,
        pmat,
        y,
        e,
        azel,
        freq,
        sat,
        iu,
        ir,
        ns,
        &[],
    )
    .0
}

#[allow(clippy::too_many_arguments)]
fn ddres_x_impl(
    rtk: &mut Rtk,
    rover: &[&Obs],
    base: &[&Obs],
    dt: f64,
    xin: &[f64],
    pmat: Option<&[f64]>,
    y: &[f64],
    e: &[f64],
    azel: &[f64],
    freq: &[f64],
    sat: &[i32],
    iu: &[usize],
    ir: &[usize],
    ns: usize,
    excluded_refs: &[(usize, usize, i32)],
) -> (DdresRows, RefSatMap) {
    let nf = active_nf(&rtk.opt);
    let x = xin.to_vec();
    let bl = ((x[0] - rtk.rb[0]).powi(2) + (x[1] - rtk.rb[1]).powi(2) + (x[2] - rtk.rb[2]).powi(2))
        .sqrt();
    let mut v = Vec::new();
    let mut h = Vec::new();
    let mut ri = Vec::new();
    let mut rj = Vec::new();
    let mut nb = vec![0usize; nf * 2];
    let mut vflg = Vec::new();
    let mut block_counts = Vec::new();
    let mut chosen_refs = Vec::new();

    // fidelity: upstream ddres discards residuals from the previous call even
    // when the satellite has no row in the current measurement set.
    for ssat in rtk.ssat.iter_mut() {
        ssat.resp = [0.0; NFREQ];
        ssat.resc = [0.0; NFREQ];
    }

    // fidelity: upstream per-constellation pairing — each system group forms
    // double differences against its own reference satellite.
    let sys_of = |rtk: &Rtk, sati: i32| -> u8 {
        if sati > 0 && sati as usize <= rtk.ssat.len() {
            rtk.ssat[sati as usize - 1].sys
        } else {
            0
        }
    };
    // fidelity: upstream outer constellation-group loop, then frequency/type.
    // Row order affects the exact floating-point accumulation order and the
    // pairing must consume the epoch-initialized ssat.sys state, not satellite-
    // number inference local to ddres.
    for group in 0..6 {
        for f in 0..nf * 2 {
            let rows_before_block = v.len();
            // reference satellite: highest elevation with valid obs within the system
            let mut iref: i32 = -1;
            for j in 0..ns {
                if !test_sysbit(sys_of(rtk, sat[j]), group) {
                    continue;
                }
                if !validobs_pair(y, iu[j], ir[j], rover.len(), f, nf) {
                    continue;
                }
                // fidelity: upstream reference retry — candidates used as the
                // reference in an earlier failed iteration are not selected again
                // for the same constellation/frequency/type row block.
                if excluded_refs
                    .iter()
                    .any(|&(eg, ef, esat)| eg == group && ef == f && esat == sat[j])
                {
                    continue;
                }
                if iref < 0 || azel[1 + iu[j] * 2] >= azel[1 + iu[iref as usize] * 2] {
                    iref = j as i32;
                }
            }
            if iref < 0 {
                continue;
            }
            let i = iref as usize;
            chosen_refs.push((group, f, sat[i]));
            for j in 0..ns {
                if i == j {
                    continue;
                }
                if !test_sysbit(sys_of(rtk, sat[j]), group) {
                    continue;
                }
                if !validobs_pair(y, iu[j], ir[j], rover.len(), f, nf) {
                    continue;
                }
                let freqi = freq[f % nf + iu[i] * nf];
                let freqj = freq[f % nf + iu[j] * nf];
                // DD residual: (y_iu_i - y_ir_i) - (y_iu_j - y_ir_j); base rows offset by rover count
                let nu = rover.len();
                let vi = y[f + iu[i] * nf * 2] - y[f + (nu + ir[i]) * nf * 2];
                let vj = y[f + iu[j] * nf * 2] - y[f + (nu + ir[j]) * nf * 2];
                let mut vv = vi - vj;
                // design row
                let mut row = vec![0.0f64; NX];
                for k in 0..3 {
                    row[k] = -e[k + iu[i] * 3] + e[k + iu[j] * 3];
                }
                // fidelity: upstream vrs ddres ionosphere injection
                // (mrtk_vrs.c:1396-1408) — per-satellite L1 iono states scaled by
                // (f0/f)^2 x the mean rover/base mapping function; phase negative,
                // code positive
                if rtk.opt.iono_est {
                    let posu = ecef2pos(&[x[0], x[1], x[2]]);
                    let posr = ecef2pos(&rtk.rb);
                    let azel_i_u = [azel[iu[i] * 2], azel[iu[i] * 2 + 1]];
                    let azel_i_r = [azel[(nu + ir[i]) * 2], azel[(nu + ir[i]) * 2 + 1]];
                    let azel_j_u = [azel[iu[j] * 2], azel[iu[j] * 2 + 1]];
                    let azel_j_r = [azel[(nu + ir[j]) * 2], azel[(nu + ir[j]) * 2 + 1]];
                    let imi = (mrtk_models::atmos::ionmapf(&posu, &azel_i_u)
                        + mrtk_models::atmos::ionmapf(&posr, &azel_i_r))
                        / 2.0;
                    let imj = (mrtk_models::atmos::ionmapf(&posu, &azel_j_u)
                        + mrtk_models::atmos::ionmapf(&posr, &azel_j_r))
                        / 2.0;
                    let f0 = 1.57542e9f64;
                    let fi = f0 / freqi;
                    let fj = f0 / freqj;
                    let sgn = if f < nf { -1.0 } else { 1.0 };
                    let didxi = sgn * fi * fi * imi;
                    let didxj = sgn * fj * fj * imj;
                    vv -= didxi * x[ii(sat[i])] - didxj * x[ii(sat[j])];
                    row[ii(sat[i])] = didxi;
                    row[ii(sat[j])] = -didxj;
                }
                if f < nf {
                    // phase: subtract ambiguity states (in cycles converted by wavelength)
                    vv -= CLIGHT / freqi * x[ib(sat[i], f)] - CLIGHT / freqj * x[ib(sat[j], f)];
                    row[ib(sat[i], f)] = CLIGHT / freqi;
                    row[ib(sat[j], f)] = -CLIGHT / freqj;
                }
                // fidelity: upstream stores the non-reference satellite residual
                // before any rejection, so rejected rows remain visible in ssat_t
                // and solution-status output.
                if f < nf {
                    rtk.ssat[sat[j] as usize - 1].resc[f] = vv;
                } else {
                    rtk.ssat[sat[j] as usize - 1].resp[f - nf] = vv;
                }
                // fidelity: conventional ddres innovation gate — threshold per type
                // with 10x relaxation when either phase bias is freshly initialized.
                // mrtk_vrs.c intentionally has no pre-filter maxinno rejection: its
                // residual_test/filter2 pipeline must see the corrupted rows so a
                // reference-satellite retry can identify the actual outlier instead
                // of incrementing rejc for every non-reference satellite.
                let thresh0 = if f < nf {
                    rtk.opt.maxinno
                } else if rtk.opt.maxinno_code >= 0.0 {
                    rtk.opt.maxinno_code
                } else {
                    rtk.opt.maxinno
                };
                if rtk.opt.mode != 12 && thresh0 > 0.0 {
                    let mut threshadj = 1.0;
                    if f < nf {
                        if let Some(pmat) = pmat {
                            let ii = ib(sat[i], f);
                            let jj = ib(sat[j], f);
                            let s0 = rtk.opt.std[0] * rtk.opt.std[0];
                            if pmat[ii + ii * NX] == s0 || pmat[jj + jj * NX] == s0 {
                                threshadj = 10.0;
                            }
                        }
                    }
                    if vv.abs() > threshadj * thresh0 {
                        if f < nf {
                            rtk.ssat[sat[j] as usize - 1].rejc[f] =
                                rtk.ssat[sat[j] as usize - 1].rejc[f].wrapping_add(1);
                        }
                        continue;
                    }
                }
                let eli = azel[1 + iu[i] * 2];
                let elj = azel[1 + iu[j] * 2];
                let frq = f % nf;
                let (mut vari, mut varj) = if rtk.opt.mode == 12 {
                    (
                        varerr_vrs(sys_of(rtk, sat[i]), eli, f, &rtk.opt, nf),
                        varerr_vrs(sys_of(rtk, sat[j]), elj, f, &rtk.opt, nf),
                    )
                } else {
                    (
                        varerr_full(
                            sys_of(rtk, sat[i]),
                            eli,
                            rover[iu[i]].snr[frq],
                            base[ir[i]].snr[frq],
                            bl,
                            dt,
                            f,
                            &rtk.opt,
                            nf,
                        ),
                        varerr_full(
                            sys_of(rtk, sat[j]),
                            elj,
                            rover[iu[j]].snr[frq],
                            base[ir[j]].snr[frq],
                            bl,
                            dt,
                            f,
                            &rtk.opt,
                            nf,
                        ),
                    )
                };
                if rtk.opt.mode == 12 && f == 1 {
                    // fidelity: mrtk_vrs.c inflates only the phase-L2 rows by
                    // (2.55/1.55)^2; code L2 rows are not scaled.
                    let scale = (2.55f64 / 1.55f64).powi(2);
                    vari *= scale;
                    varj *= scale;
                }
                if rtk.opt.mode != 12 && f < nf {
                    if rover[iu[i]].lli[frq] & 0x02 != 0 {
                        vari += 0.01;
                    }
                    if rover[iu[j]].lli[frq] & 0x02 != 0 {
                        varj += 0.01;
                    }
                }
                ri.push(vari);
                rj.push(varj);
                /* fidelity: conventional relpos flags valid observations on
                 * code rows (the upstream E5 deadlock revert); VRS relpos flags
                 * phase rows and marks the satellites as used in the solution. */
                let valid_row = if rtk.opt.mode == 12 { f < nf } else { f >= nf };
                if valid_row {
                    let frq = f % nf;
                    rtk.ssat[sat[i] as usize - 1].vsat[frq] = 1;
                    rtk.ssat[sat[j] as usize - 1].vsat[frq] = 1;
                    if rtk.opt.mode == 12 {
                        rtk.ssat[sat[i] as usize - 1].vs = true;
                        rtk.ssat[sat[j] as usize - 1].vs = true;
                    }
                }
                v.push(vv);
                h.extend_from_slice(&row);
                nb[f] += 1;
                vflg.push(
                    ((sat[i] as u32) << 16)
                        | ((sat[j] as u32) << 8)
                        | (((if f < nf { 0u32 } else { 1u32 }) << 4) | ((f % nf) as u32)),
                );
            }
            /* fidelity: upstream ddcov blocks are each constellation/frequency/
             * type segment, not aggregated frequency bands. With the upstream
             * constellation-major row order, aggregating bands mixes independent
             * reference satellites and corrupts the covariance handed to the
             * filter. */
            block_counts.push(v.len() - rows_before_block);
        }
    }
    // ddcov: build R from SD variances per constellation/frequency/type block
    let nv = v.len();
    let mut r = vec![0.0f64; nv * nv];
    let mut k0 = 0usize;
    for &nbb in &block_counts {
        for ii in 0..nbb {
            for jj in 0..nbb {
                r[k0 + ii + (k0 + jj) * nv] =
                    ri[k0 + ii] + if ii == jj { rj[k0 + ii] } else { 0.0 };
            }
        }
        k0 += nbb;
    }
    if std::env::var("NV_DEBUG").is_ok() {
        eprintln!(
            "DDDBG ns={} nb={:?} nv={} sats={:?}",
            ns,
            nb,
            nv,
            sat.iter().take(ns).collect::<Vec<_>>()
        );
    }
    ((v, h, r, nv, nb, vflg), chosen_refs)
}

fn validobs_pair(y: &[f64], i: usize, jbase: usize, nu: usize, f: usize, nf: usize) -> bool {
    let jj = nu + jbase;
    y[f + i * nf * 2] != 0.0
        && y[f + jj * nf * 2] != 0.0
        && (f < nf || (y[f - nf + i * nf * 2] != 0.0 && y[f - nf + jj * nf * 2] != 0.0))
}

/// fidelity: restamb — restore fixed ambiguity values into xa
#[allow(dead_code)]
fn restamb(rtk: &Rtk, bias: &[f64], xa: &mut [f64]) {
    let nf = active_nf(&rtk.opt);
    for i in 0..NX {
        xa[i] = rtk.x[i];
    }
    let mut nv = 0;
    for f in 0..nf {
        let mut index = Vec::new();
        for i in 0..MAXSAT {
            if rtk.ssat[i].fix[f] != 2 {
                continue;
            }
            index.push(ib(i as i32 + 1, f));
        }
        if index.len() < 2 {
            continue;
        }
        xa[index[0]] = rtk.x[index[0]];
        for i in 1..index.len() {
            xa[index[i]] = xa[index[0]] - bias[nv];
            nv += 1;
        }
    }
}

/// fidelity: test_sys — constellation group membership, exact-match semantics
/// (m=0 GPS/SBS, 1 GLO, 2 GAL, 3 BDS, 4 QZS, 5 IRN)
fn test_sys(sys: u8, m: usize) -> bool {
    // fidelity: upstream bitmasks SYS_QZS=0x10 SYS_CMP=0x20 (mrtk_const.h) —
    // the lane historically had CMP/QZS swapped (latent while only GPS was exercised)
    match sys {
        1 | 2 => m == 0, // SYS_GPS / SYS_SBS
        4 => m == 1,     // SYS_GLO
        8 => m == 2,     // SYS_GAL
        32 => m == 3,    // SYS_CMP
        16 => m == 4,    // SYS_QZS
        64 => m == 5,    // SYS_IRN
        _ => false,
    }
}

const SYS_SBS: i32 = 2;

/// fidelity: ddidx — build SD→DD pair index, set fix flags, per-system reference
/// satellites with constellation AR switches (glomodear/bdsmodear) and elmaskar
fn ddidx(rtk: &mut Rtk, gps: i32, glo: i32, sbs: i32) -> (Vec<(usize, usize)>, usize) {
    let na = NR;
    let nf = active_nf(&rtk.opt);
    let mut ix = Vec::new();
    for i in 0..MAXSAT {
        for f in 0..NFREQ {
            rtk.ssat[i].fix[f] = 0;
        }
    }
    // fidelity: upstream falls back to elmin when pos2-arelmask is unset
    let elmaskar = if rtk.opt.elmaskar > 0.0 {
        rtk.opt.elmaskar
    } else {
        rtk.opt.elmin
    };
    for m in 0..6usize {
        // fidelity: AR-off constellations never form pairs — glomodear checked here
        // as in RTKLIB/MALIB (the manage_amb glo argument alone is 1 for off)
        let nofix = (m == 0 && gps == 0)
            || (m == 1 && (glo == 0 || rtk.opt.glomodear == 0))
            || (m == 3 && rtk.opt.bdsmodear == 0);
        for f in 0..nf {
            let k = na + MAXSAT * f;
            // find reference satellite
            let mut iref: i32 = -1;
            for i in k..k + MAXSAT {
                let si = i - k;
                if rtk.x[i] == 0.0 || !test_sys(rtk.ssat[si].sys, m) || rtk.ssat[si].vsat[f] == 0 {
                    continue;
                }
                if (if rtk.opt.mode == 12 {
                    rtk.ssat[si].lock[f] > 0
                } else {
                    rtk.ssat[si].lock[f] >= 0
                }) && (rtk.ssat[si].slip[f] & 2) == 0
                    && rtk.ssat[si].azel[1] >= elmaskar
                    && !nofix
                {
                    rtk.ssat[si].fix[f] = 2;
                    iref = i as i32;
                    break;
                } else {
                    rtk.ssat[si].fix[f] = 1;
                }
            }
            if iref < 0 {
                continue;
            }
            let ii = iref as usize;
            let mut n = 0;
            for j in k..k + MAXSAT {
                if j == ii {
                    continue;
                }
                let sj = j - k;
                if rtk.x[j] == 0.0 || !test_sys(rtk.ssat[sj].sys, m) || rtk.ssat[sj].vsat[f] == 0 {
                    continue;
                }
                // fidelity: SBAS excluded unless the sbs flag is set
                if sbs == 0 && rtk.ssat[sj].sys as i32 == SYS_SBS {
                    continue;
                }
                if (if rtk.opt.mode == 12 {
                    rtk.ssat[sj].lock[f] > 0
                } else {
                    rtk.ssat[sj].lock[f] >= 0
                }) && (rtk.ssat[sj].slip[f] & 2) == 0
                    && rtk.ssat[sj].azel[1] >= elmaskar
                    && !nofix
                {
                    ix.push((ii, j));
                    rtk.ssat[sj].fix[f] = 2;
                    n += 1;
                } else {
                    rtk.ssat[sj].fix[f] = 1;
                }
            }
            if n == 0 {
                rtk.ssat[ii - k].fix[f] = 1;
            }
        }
    }
    let nb = ix.len();
    (ix, nb)
}

/// test-visible entry — fidelity: upstream resamb_LAMBDA(rtk,bias,xa,gps,glo,sbs)
/// return codes: -1 abort (insufficient DD pairs), 0 validation failed, 1 fixed
pub fn resamb_lambda_entry(rtk: &mut Rtk, gps: i32, glo: i32, sbs: i32) -> i32 {
    rtk.ratio = 0.0;
    rtk.nb_ar = 0;
    let (_ix, nb) = ddidx(rtk, gps, glo, sbs);
    if nb == 0 || (nb as i32) < rtk.opt.minfixsats - 1 {
        return -1;
    }
    resamb_lambda(rtk)
}

/// test-visible entry — fidelity: ddidx pair selection under constellation AR switches
pub fn ddidx_entry(rtk: &mut Rtk, gps: i32, glo: i32, sbs: i32) -> Vec<(usize, usize)> {
    ddidx(rtk, gps, glo, sbs).0
}

fn upstream_sol_ratio(s0: f64, s1: f64) -> f64 {
    // fidelity: rtk->sol.ratio is a float field in upstream. The float rounding
    // happens before the 999.9 cap; validation still uses the raw double quotient.
    let mut ratio = if s0 > 0.0 { (s1 / s0) as f32 } else { 0.0 };
    if ratio > 999.9 {
        ratio = 999.9;
    }
    ratio as f64
}

/// fidelity: resamb_LAMBDA — DD transformation, LAMBDA, ratio test, fixed-solution transform
/// upstream return codes: -1 abort (insufficient DD pairs), 0 validation failed, 1 fixed
fn resamb_lambda(rtk: &mut Rtk) -> i32 {
    let na = NR;
    let nx = NX;
    rtk.ratio = 0.0;
    rtk.nb_ar = 0;
    let (ix, nb) = ddidx(rtk, 1, 1, 0);
    // fidelity: nb==0 or below minfixsats aborts the search before lambda()
    if nb == 0 || (nb as i32) < rtk.opt.minfixsats - 1 {
        return -1;
    }
    rtk.nb_ar = nb;
    // y = D x
    let mut y = vec![0.0; nb];
    for i in 0..nb {
        y[i] = rtk.x[ix[i].0] - rtk.x[ix[i].1];
    }
    // DP[i + j*nb] = P[ix0 + (na+j)*nx] - P[ix1 + (na+j)*nx]
    let mut dp = vec![0.0; nb * (nx - na)];
    for j in 0..nx - na {
        for i in 0..nb {
            dp[i + j * nb] = rtk.p[ix[i].0 + (na + j) * nx] - rtk.p[ix[i].1 + (na + j) * nx];
        }
    }
    // Qb[i + j*nb] = DP[i + (ixj0-na)*nb] - DP[i + (ixj1-na)*nb]
    let mut qb = vec![0.0; nb * nb];
    for j in 0..nb {
        for i in 0..nb {
            qb[i + j * nb] = dp[i + (ix[j].0 - na) * nb] - dp[i + (ix[j].1 - na) * nb];
        }
    }
    // Qab[i + j*na] = P[i + ixj0*nx] - P[i + ixj1*nx]  (na x nb col-major)
    let mut qab = vec![0.0; na * nb];
    for j in 0..nb {
        for i in 0..na {
            qab[i + j * na] = rtk.p[i + ix[j].0 * nx] - rtk.p[i + ix[j].1 * nx];
        }
    }
    // LAMBDA
    let mut bmat = vec![0.0; nb * 2];
    let mut sv = vec![0.0; 2];
    if lambda(nb, 2, &y, &qb, &mut bmat, &mut sv) != 0 {
        return 0;
    }
    rtk.ratio = upstream_sol_ratio(sv[0], sv[1]);
    // fidelity: upstream validation — nb-dependent F-distribution threshold
    // (vrs semantics) when alphaar row is in range; fixed arthres otherwise
    let thres = if rtk.opt.alphaar < 6 {
        let col = (nb.max(1) - 1).min(59);
        QFRTK[rtk.opt.alphaar][col]
    } else {
        rtk.opt.arthres
    };
    if sv[0] <= 0.0 || sv[1] / sv[0] < thres {
        return 0;
    }
    // validation passed: xa = x - Qab Qb^-1 (b - y_resid)
    let mut bias = vec![0.0; nb];
    for i in 0..nb {
        bias[i] = bmat[i]; // best candidate, first column
    }
    // resid = y - b ; db = Qb^-1 resid
    let mut resid = vec![0.0; nb];
    for i in 0..nb {
        resid[i] = y[i] - bias[i];
    }
    let mut qbm = Mat::from_col_major(nb, nb, qb.clone());
    if mrtk_core::linalg::matinv(&mut qbm).is_err() {
        return 0;
    }
    let mut db = vec![0.0; nb];
    for i in 0..nb {
        let mut acc = 0.0;
        for j in 0..nb {
            acc += qbm.get(i, j) * resid[j];
        }
        db[i] = acc;
    }
    // xa = x - Qab db  (na states)
    for i in 0..na {
        rtk.xa[i] = rtk.x[i];
        let mut acc = 0.0;
        for j in 0..nb {
            acc += qab[i + j * na] * db[j];
        }
        rtk.xa[i] -= acc;
    }
    // Pa = Pa - Qab Qb^-1 Qab'
    for i in 0..na {
        for j in 0..na {
            rtk.pa[i + j * na] = rtk.p[i + j * nx];
        }
    }
    // QQ = Qab Qb^-1 (na x nb)
    let mut qq = vec![0.0; na * nb];
    for i in 0..na {
        for j in 0..nb {
            let mut acc = 0.0;
            for k2 in 0..nb {
                acc += qab[i + k2 * na] * qbm.get(k2, j);
            }
            qq[i + j * na] = acc;
        }
    }
    for i in 0..na {
        for j in 0..na {
            let mut acc = 0.0;
            for k2 in 0..nb {
                acc += qq[i + k2 * na] * qab[j + k2 * na];
            }
            rtk.pa[i + j * na] -= acc;
        }
    }
    // restamb: restore SD ambiguities into xa beyond na
    restamb_full(rtk, &bias);
    // fidelity: upstream resamb returns the DD pair count on success — the
    // caller's retry logic tests >1 (mrtk_vrs.c:2430); returning 1 here made
    // every successful first pass fall through into the exclusion trials, with
    // the final outcome decided by the LAST trial instead of the first pass —
    // epochs with ratio 5-9.7 failing to fix until the final-trial pairing
    // happened to pass (TTFF 60s vs upstream 5s conviction, 12-23)
    nb as i32
}

/// fidelity: restamb — fill xa with fixed SD ambiguities reconstructed from
/// DD biases. The reference satellite keeps its float absolute ambiguity;
/// non-reference ambiguities are reference-minus-integer-DD-bias in the same
/// constellation/frequency/satellite order as ddidx.
fn restamb_full(rtk: &mut Rtk, bias: &[f64]) {
    for i in NR..NX {
        rtk.xa[i] = rtk.x[i];
    }
    let mut nv = 0usize;
    // fidelity: conventional restamb scans m<5; VRS restamb scans m<6.
    let groups = if rtk.opt.mode == 12 { 6 } else { 5 };
    let nf = active_nf(&rtk.opt);
    for m in 0..groups {
        for f in 0..nf {
            let mut index = Vec::new();
            for i in 0..MAXSAT {
                if !test_sys(rtk.ssat[i].sys, m) || rtk.ssat[i].fix[f] != 2 {
                    continue;
                }
                index.push(ib(i as i32 + 1, f));
            }
            if index.len() < 2 {
                continue;
            }
            let reference = index[0];
            rtk.xa[reference] = rtk.x[reference];
            for &idx in index.iter().skip(1) {
                // ddidx and this restoration scan use the same ordering; a short
                // bias vector is an invariant violation and must fail loudly.
                rtk.xa[idx] = rtk.xa[reference] - bias[nv];
                nv += 1;
            }
        }
    }
}

/// fidelity: relpos epilogue slip-counter update. Upstream scans
/// every satellite, not only the currently paired set, and increments when the
/// low slip bit survived udbias/detector processing for this epoch.
fn count_cycle_slips(rtk: &mut Rtk) {
    let nf = active_nf(&rtk.opt);
    for ssat in rtk.ssat.iter_mut() {
        for f in 0..nf {
            if ssat.slip[f] & 1 != 0 {
                ssat.slipc[f] += 1;
            }
        }
    }
}

/// Unconditional ssat epilogue reached after relpos temporal update, even when
/// the measurement iteration later degrades stat to SOLQ_NONE. fidelity order:
/// phase memory, paired-rover SNR, then slip counters.
fn relpos_ssat_epilogue(
    rtk: &mut Rtk,
    input_rover: &[&Obs],
    input_base: &[&Obs],
    rover: &[&Obs],
    sat: &[i32],
    iu: &[usize],
) {
    save_phase_memory(rtk, input_rover, input_base);
    let nf = active_nf(&rtk.opt);
    for i in 0..sat.len() {
        for f in 0..nf {
            rtk.ssat[sat[i] as usize - 1].snr[f] = obs_snr_units(rover[iu[i]], f as i32) as u16;
        }
    }
    count_cycle_slips(rtk);
}

/// Recompute rover/base UD residuals and DD residuals at the fixed solution.
/// fidelity: the fixed-solution validation pass in relpos. Upstream passes
/// P=NULL here, so freshly initialized ambiguities do not receive the 10x
/// innovation-gate relaxation used in the float measurement update.
#[allow(clippy::too_many_arguments)]
fn fixed_postfit_ddres(
    rtk: &mut Rtk,
    rover: &[&Obs],
    base: &[&Obs],
    rs: &[f64],
    dts: &[f64],
    y: &[f64],
    e: &[f64],
    azel: &[f64],
    freq: &[f64],
    sat: &[i32],
    iu: &[usize],
    ir: &[usize],
    ns: usize,
    dt: f64,
    excluded_refs: &[(usize, usize, i32)],
) -> Option<(Vec<f64>, Vec<f64>, Vec<f64>, usize, Vec<usize>, Vec<u32>)> {
    let nu = rover.len();
    let nf = active_nf(&rtk.opt);
    // fidelity: upstream preserves the existing base-station half of y/e/azel/freq
    // (including any time interpolation) and recomputes only the rover half at xa.
    let mut y2 = y.to_vec();
    let mut e2 = e.to_vec();
    let mut az2 = azel.to_vec();
    let mut fq2 = freq.to_vec();
    let xa_pos = [rtk.xa[0], rtk.xa[1], rtk.xa[2]];
    let mut yr = vec![0.0; nu * nf * 2];
    let mut er = vec![0.0; nu * 3];
    let mut ar = vec![0.0; nu * 2];
    let mut fr = vec![0.0; nu * nf];
    if !zdres(
        rover,
        &rs[0..nu * 6],
        &dts[0..nu * 2],
        &xa_pos,
        &mut yr,
        &mut er,
        &mut ar,
        &mut fr,
        0,
        &rtk.opt,
        rtk.pcv_rover.as_ref(),
    ) {
        return None;
    }
    for i in 0..nu * nf * 2 {
        y2[i] = yr[i];
    }
    for i in 0..nu * 3 {
        e2[i] = er[i];
    }
    for i in 0..nu * 2 {
        az2[i] = ar[i];
    }
    for i in 0..nu * nf {
        fq2[i] = fr[i];
    }
    let xa = rtk.xa.clone();
    let ((v, h, r, nv, nb, vflg), _refs) = ddres_x_impl(
        rtk,
        rover,
        base,
        dt,
        &xa,
        None,
        &y2,
        &e2,
        &az2,
        &fq2,
        sat,
        iu,
        ir,
        ns,
        excluded_refs,
    );
    Some((v, h, r, nv, nb, vflg))
}

/// per-epoch RTK processing. fidelity: rtkpos core chain for the current
/// GPS/QZSS dual-frequency kinematic lane.
/// rover/base: epoch observations; seed: the mandatory SPP position/velocity
/// and ssat azimuth/elevation state upstream rtkpos receives from pntpos.
/// returns (position, is_fixed)
pub fn process_epoch(
    rtk: &mut Rtk,
    time: mrtk_core::time::Gtime,
    rover: &[&Obs],
    base: &[&Obs],
    nav: &Nav,
    seed: &RtkSppSeed,
) -> Option<([f64; 3], bool)> {
    // merge obs arrays: rover first then base (upstream layout)
    if rover.is_empty() || base.is_empty() {
        return None;
    }
    // fidelity: upstream rtkpos saves the previous receiver-clock-corrected
    // sol.time before pntpos and updates rtk.tt before dispatching to relative
    // positioning, even when that epoch later has no common satellites.
    let tt = if rtk.prev_sol_time.sec == 0 {
        0.0
    } else {
        seed.time.timediff(&rtk.prev_sol_time)
    };
    rtk.tt = tt;
    rtk.prev_sol_time = seed.time;
    // fidelity: rtkpos suppresses the single-solution fallback before relpos
    // in the default post-processing lane; a successful relpos overwrites this.
    rtk.sol_stat = 0;
    // fidelity: rtkpos runs after the SPP seed; pntpos clears every ssat azel
    // and writes the seed solution's per-satellite geometry before relpos starts.
    // relpos itself never overwrites these values with its measurement zdres pass.
    // Conventional relpos clears only snr[1..] and therefore preserves the
    // seed's primary SNR; mrtk_vrs.c clears every SNR slot instead.
    for (i, ssat) in rtk.ssat.iter_mut().enumerate() {
        ssat.sys = sysbit_for_sat(i as i32 + 1);
        ssat.azel = [0.0; 2];
        ssat.vsat = [0; NFREQ];
        ssat.vs = false;
        for snr in ssat.snr.iter_mut() {
            *snr = 0;
        }
    }
    for row in &seed.sats {
        if (1..=MAXSAT as i32).contains(&row.sat) {
            let ssat = &mut rtk.ssat[row.sat as usize - 1];
            ssat.azel = row.azel;
            if rtk.opt.mode != 12 {
                ssat.snr[0] = row.snr;
            }
            ssat.vs = row.valid;
        }
    }
    // fidelity: upstream sorts observations by satellite before processing —
    // the selsat merge-join requires ascending order; file-order input silently
    // dropped every satellite after the first descent (vrs lane kept only
    // 26/29/32 of 6 valid GPS sats, 12-23)
    // beyond-range sats would corrupt the ssat/state indexing. NO_QZS is an
    // ablation probe, not an upstream configuration surface.
    let qzs_on = std::env::var("NO_QZS").is_err();
    let input_rover = rover;
    let input_base = base;
    let in_lane = |sat: i32| {
        matches!(satno2sysprn(sat), Some((NavSys::Gps | NavSys::Gal, _)))
            || (matches!(satno2sysprn(sat), Some((NavSys::Qzs, _))) && qzs_on)
    };
    let mut rover_s: Vec<&Obs> = rover.iter().copied().filter(|o| in_lane(o.sat)).collect();
    rover_s.sort_by_key(|o| o.sat);
    let mut base_s: Vec<&Obs> = base.iter().copied().filter(|o| in_lane(o.sat)).collect();
    base_s.sort_by_key(|o| o.sat);
    let rover = rover_s.as_slice();
    let base = base_s.as_slice();
    let nu = rover.len();
    let nr = base.len();
    let nf = active_nf(&rtk.opt);
    if nu == 0 || nr == 0 {
        return None;
    }
    let mut all: Vec<&Obs> = Vec::new();
    all.extend_from_slice(rover);
    all.extend_from_slice(base);
    let satpos = satposs_rtk(time, &all, nav);
    let mut rs = vec![0.0; all.len() * 6];
    let mut dts = vec![0.0; all.len() * 2];
    for (i, sp) in satpos.iter().enumerate() {
        if !sp.0 {
            continue;
        }
        rs[i * 6] = sp.1[0];
        rs[i * 6 + 1] = sp.1[1];
        rs[i * 6 + 2] = sp.1[2];
        dts[i * 2] = sp.2;
    }
    let mut y = vec![0.0; all.len() * nf * 2];
    let mut e = vec![0.0; all.len() * 3];
    let mut azel = vec![0.0; all.len() * 2];
    let mut freq = vec![0.0; all.len() * nf];
    let rover_slice: Vec<&Obs> = rover.to_vec();
    let base_slice: Vec<&Obs> = base.to_vec();
    // fidelity: dt = timediff(rover epoch, first base obs); intpres may widen
    // it to the farther side of the interpolation interval.
    let mut dte = rover[0].time.timediff(&base[0].time);
    // fidelity: upstream relpos computes only the base UD residuals before
    // satellite selection; rover zdres first occurs inside the measurement
    // iteration at xp, never as a preliminary state-dependent pass.
    {
        let mut yb = vec![0.0; nr * nf * 2];
        let mut eb = vec![0.0; nr * 3];
        let mut ab = vec![0.0; nr * 2];
        let mut fb = vec![0.0; nr * nf];
        let rsb: Vec<f64> = rs[nu * 6..(nu + nr) * 6].to_vec();
        let dtb: Vec<f64> = dts[nu * 2..(nu + nr) * 2].to_vec();
        if !zdres(
            &base_slice,
            &rsb,
            &dtb,
            &rtk.rb,
            &mut yb,
            &mut eb,
            &mut ab,
            &mut fb,
            1,
            &rtk.opt,
            rtk.pcv_base.as_ref(),
        ) {
            return None;
        }
        if rtk.opt.intpref {
            dte = intpres(time, &base_slice, nav, rtk, &mut yb);
        }
        for i in 0..nr * nf * 2 {
            y[nu * nf * 2 + i] = yb[i];
        }
        for i in 0..nr * 2 {
            azel[nu * 2 + i] = ab[i];
        }
        for i in 0..nr * nf {
            freq[nu * nf + i] = fb[i];
        }
    }
    // selsat: common satellites by matching sat id, base elevation above mask
    let mut sat = Vec::new();
    let mut iu = Vec::new();
    let mut ir = Vec::new();
    let mut i = 0;
    let mut j = 0;
    // rover and base arrays individually sorted by sat? ensure ordering
    while i < nu && j < nr {
        let si = rover[i].sat;
        let sj = base[j].sat;
        if si < sj {
            i += 1;
        } else if si > sj {
            j += 1;
        } else {
            // fidelity: upstream VRS selsat rejects a reference pairing when
            // the rover epoch is more than 1 s before the reference epoch.
            // Conventional RTK selsat has no such guard.
            let vrs_rover_before_reference =
                rtk.opt.mode == 12 && rover[i].time.timediff(&base[j].time) < -1.0;
            if azel[1 + (nu + j) * 2] >= rtk.opt.elmin && !vrs_rover_before_reference {
                sat.push(si);
                iu.push(i);
                ir.push(j);
            }
            i += 1;
            j += 1;
        }
    }
    if std::env::var("RTK_DEBUG_SELSAT").is_ok() {
        eprintln!(
            "SELSAT rover={:?} base={:?}",
            rover.iter().map(|o| o.sat).collect::<Vec<_>>(),
            base.iter().map(|o| o.sat).collect::<Vec<_>>()
        );
        eprintln!("SELSAT epoch: kept={:?}", sat);
        for k in 0..sat.len() {
            eprintln!(
                "  sat{} elu={:.1} elr={:.1}",
                sat[k],
                azel[1 + iu[k] * 2].to_degrees(),
                azel[1 + (nu + ir[k]) * 2].to_degrees()
            );
        }
        // also print excluded low-elevation candidates seen in rover
        for ii in 0..nu {
            if !sat.contains(&rover[ii].sat) {
                eprintln!(
                    "  EXCL sat{} elu={:.1}",
                    rover[ii].sat,
                    azel[1 + ii * 2].to_degrees()
                );
            }
        }
    }
    let ns = sat.len();
    if std::env::var("RTK_DEBUG").is_ok() {
        eprintln!("epoch dbg: nu={} nr={} ns={}", nu, nr, ns);
    }
    if ns == 0 && rtk.opt.mode != 12 {
        return None;
    }
    // time update
    // fidelity: upstream udpos — two regimes (mrtk_rtkpos.c:559/578):
    // dynamics=OFF re-seeds the position from the per-epoch single solution every
    // epoch; dynamics=ON initializes only when zero and propagates the state —
    // per-epoch resets in the ON regime destroy all accumulated position
    // information (posvar pinned at 300-600 m² for 39 minutes, AR blocked by the
    // posvar gate, 12-27)
    // fidelity: upstream udpos full mechanics (mrtk_rtkpos.c:545-660)
    if rtk.opt.mode != 5 && rtk.x[0] == 0.0 && rtk.x[1] == 0.0 && rtk.x[2] == 0.0 {
        for k in 0..3 {
            initx(&mut rtk.x, &mut rtk.p, seed.rr[k], VAR_POS, k);
        }
        if rtk.opt.dynamics {
            for k in 3..6 {
                initx(&mut rtk.x, &mut rtk.p, seed.vel[k - 3], VAR_VEL, k);
            }
            for k in 6..9 {
                initx(&mut rtk.x, &mut rtk.p, 1e-6, VAR_ACC, k);
            }
        }
    }
    if rtk.opt.mode == 5 {
        // fidelity: udpos fixed mode — upstream returns before all other position
        // temporal-update branches after pinning x/P to the explicit rover position.
        for k in 0..3 {
            initx(&mut rtk.x, &mut rtk.p, rtk.opt.ru[k], 1e-8, k);
        }
    } else if rtk.opt.mode == 3 {
        // fidelity: udpos static mode — after first initialization the position
        // state is neither re-seeded nor propagated, so measurements accumulate
        // covariance information across epochs.
    } else if !rtk.opt.dynamics {
        for k in 0..3 {
            initx(&mut rtk.x, &mut rtk.p, seed.rr[k], VAR_POS, k);
        }
    } else {
        let mut var = 0.0;
        for k in 0..3 {
            var += rtk.p[k + k * NX];
        }
        var /= 3.0;
        if var > VAR_POS {
            // fidelity: upstream reset — large variance reinitializes all nine
            for k in 0..3 {
                initx(&mut rtk.x, &mut rtk.p, seed.rr[k], VAR_POS, k);
            }
            for k in 3..6 {
                initx(&mut rtk.x, &mut rtk.p, seed.vel[k - 3], VAR_VEL, k);
            }
            for k in 6..9 {
                initx(&mut rtk.x, &mut rtk.p, 1e-6, VAR_ACC, k);
            }
        } else {
            crate::udpos_dyn::udpos_dyn(
                &mut rtk.x,
                &mut rtk.p,
                NX,
                tt,
                rtk.opt.prn[3],
                rtk.opt.prn[4],
                if rtk.opt.mode == 12 {
                    // fidelity: VRS udpos always applies the acceleration
                    // coupling; the conventional converged-position gate is
                    // not present in mrtk_vrs.c.
                    f64::INFINITY
                } else {
                    rtk.opt.thresar1
                },
            );
        }
    }
    if rtk.opt.mode == 12 {
        udbias_vrs(rtk, tt, rover);
        if rtk.opt.iono_est {
            // fidelity: upstream udstate order — udbias_ppp then udion. The
            // rover-wide input set is intentional: ionosphere states are not
            // limited to satellites sharing a base observation.
            udion_vrs(rtk, tt, input_rover);
        }
    } else {
        udbias(rtk, tt, rover, base, &sat, &iu, &ir, ns);
    }
    // fidelity: upstream relposvrs performs udstate before rejecting an epoch
    // with no common satellites, so correction-startup gaps still propagate
    // position, bias, and ionosphere states. Conventional relpos returns before
    // udstate and therefore never reaches this point with ns == 0.
    if ns == 0 {
        return None;
    }
    // measurement update on local copies, iterating zdres+ddres+filter (fidelity: relpos)
    let mut xp = rtk.x.clone();
    let mut pp = rtk.p.clone();
    let mut qproc = vec![0.0; NX * NX];
    let mut ok = false;
    #[allow(unused_assignments)]
    let mut v = Vec::new();
    #[allow(unused_assignments)]
    let mut h = Vec::new();
    #[allow(unused_assignments)]
    let mut r = Vec::new();
    #[allow(unused_assignments)]
    let mut nv = 0usize;
    #[allow(unused_assignments)]
    let mut vflg = Vec::new();
    let maxref = if rtk.opt.mode == 12 { 2 } else { 1 };
    let mut excluded_refs: Vec<(usize, usize, i32)> = Vec::new();
    'reference_retry: for refiter in 0..maxref {
        // fidelity: upstream matcpy(Pp, rtk->P) before each filter() — covariance
        // relinearizes but never accumulates multiple measurement updates per epoch.
        // A failed VRS reference attempt is restarted from the original float state.
        xp.copy_from_slice(&rtk.x);
        pp.copy_from_slice(&rtk.p);
        let ru2 = [xp[0], xp[1], xp[2]];
        let mut yr = vec![0.0; nu * nf * 2];
        let mut er = vec![0.0; nu * 3];
        let mut ar = vec![0.0; nu * 2];
        let mut fr = vec![0.0; nu * nf];
        let rsr: Vec<f64> = rs[0..nu * 6].to_vec();
        let dtr: Vec<f64> = dts[0..nu * 2].to_vec();
        if !zdres(
            &rover_slice,
            &rsr,
            &dtr,
            &ru2,
            &mut yr,
            &mut er,
            &mut ar,
            &mut fr,
            0,
            &rtk.opt,
            rtk.pcv_rover.as_ref(),
        ) {
            rtk.nfix = 0;
            relpos_ssat_epilogue(rtk, input_rover, input_base, rover, &sat, &iu);
            return None;
        }
        for i in 0..nu * nf * 2 {
            y[i] = yr[i];
        }
        for i in 0..nu * 3 {
            e[i] = er[i];
        }
        for i in 0..nu * 2 {
            azel[i] = ar[i];
        }
        for i in 0..nu * nf {
            freq[i] = fr[i];
        }
        let ((v0, h0, r0, nv0, _nb0, vflg0), refs0) = ddres_x_impl(
            rtk,
            rover,
            base,
            dte,
            &xp,
            Some(&pp),
            &y,
            &e,
            &azel,
            &freq,
            &sat,
            &iu,
            &ir,
            ns,
            &excluded_refs,
        );
        if std::env::var("NV_DEBUG").is_ok() {
            eprintln!(
                "NVDBG t={:.1} nv={} posvar_pre={:.4}",
                time.sec as f64 + time.frac,
                nv0,
                (pp[0] + pp[1 + NX] + pp[2 + 2 * NX]) / 3.0
            );
        }
        if nv0 < 4 {
            // fidelity: upstream does not reference-retry an epoch with no DD system.
            break;
        }
        let updated = if rtk.opt.mode == 12 {
            if let Some((_chi, qp)) =
                filter2_update(rtk, &mut xp, &mut pp, &h0, &v0, &r0, NX, nv0, &vflg0)
            {
                qproc = qp;
                true
            } else {
                false
            }
        } else {
            filter_joseph(&mut xp, &mut pp, &h0, &v0, &r0, NX, nv0)
        };
        if !updated {
            if refiter + 1 < maxref {
                excluded_refs.extend(refs0);
                continue;
            }
            break;
        }

        // postfit validation residuals at final xp, using the same reference-satellite
        // retry candidates as the measurement update (upstream order=FST/SND pair).
        let ru2 = [xp[0], xp[1], xp[2]];
        let mut yr = vec![0.0; nu * nf * 2];
        let mut er = vec![0.0; nu * 3];
        let mut ar = vec![0.0; nu * 2];
        let mut fr = vec![0.0; nu * nf];
        let rsr: Vec<f64> = rs[0..nu * 6].to_vec();
        let dtr: Vec<f64> = dts[0..nu * 2].to_vec();
        if !zdres(
            &rover_slice,
            &rsr,
            &dtr,
            &ru2,
            &mut yr,
            &mut er,
            &mut ar,
            &mut fr,
            0,
            &rtk.opt,
            rtk.pcv_rover.as_ref(),
        ) {
            rtk.nfix = 0;
            relpos_ssat_epilogue(rtk, input_rover, input_base, rover, &sat, &iu);
            return None;
        }
        for i in 0..nu * nf * 2 {
            y[i] = yr[i];
        }
        for i in 0..nu * 3 {
            e[i] = er[i];
        }
        for i in 0..nu * 2 {
            azel[i] = ar[i];
        }
        for i in 0..nu * nf {
            freq[i] = fr[i];
        }
        let dte2 = rover[0].time.timediff(&base[0].time);
        let ((v1, h1, r1, nv1, _nb1, vflg1), _refs1) = ddres_x_impl(
            rtk,
            rover,
            base,
            dte2,
            &xp,
            Some(&pp),
            &y,
            &e,
            &azel,
            &freq,
            &sat,
            &iu,
            &ir,
            ns,
            &excluded_refs,
        );
        v = v1;
        h = h1;
        r = r1;
        nv = nv1;
        vflg = vflg1;
        let float_rejected = if rtk.opt.mode == 12 {
            let chi1 = filter2_validate(rtk, &xp, &pp, &h, &v, &r, NX, nv, &vflg);
            nv >= 1 && chi1.is_some_and(|chi| chi >= 100.0)
        } else {
            nv >= 1 && !valpos(&v, &r, nv, 4.0)
        };
        if float_rejected {
            if refiter + 1 < maxref {
                excluded_refs.extend(refs0);
                continue;
            }
            break 'reference_retry;
        }
        ok = true;
        break;
    }
    if rtk.opt.mode == 12 {
        update_adaptive_process_noise(rtk, input_rover, &qproc);
    }
    if !ok {
        rtk.nfix = 0;
        relpos_ssat_epilogue(rtk, input_rover, input_base, rover, &sat, &iu);
        return None;
    }
    rtk.x.copy_from_slice(&xp);
    rtk.p.copy_from_slice(&pp);
    let mut valid_l1 = 0usize;
    for i in 0..ns {
        let si = sat[i] as usize - 1;
        for f in 0..nf {
            if rtk.ssat[si].vsat[f] == 0 {
                continue;
            }
            rtk.ssat[si].lock[f] += 1;
            rtk.ssat[si].outc[f] = 0;
            if f == 0 {
                valid_l1 += 1;
            }
        }
    }
    // fidelity: upstream sol.ns counts valid L1 phase rows, not every common
    // satellite; ns<4 degrades a float solution to SOLQ_DGPS rather than failing.
    rtk.sol_ns = valid_l1;
    let mut sol_stat = if rtk.opt.mode <= 1 { 4 } else { 2 };
    if valid_l1 < 4 {
        sol_stat = 4;
    }
    // fidelity: manage_amb_LAMBDA posvar gate — AR is skipped entirely when the mean
    // position variance exceeds thresar[1] (default 0.9999); ratio is zeroed in that case.
    // skipping the gate made ratio differ from upstream exactly in high-covariance epochs
    // (ledger D2r); positions unaffected because the fixed solution was rejected anyway.
    let mut posvar = 0.0f64;
    for i in 0..3 {
        posvar += rtk.p[i + i * NX];
    }
    posvar /= 3.0;
    let armode_on = rtk.opt.mode > 1 && rtk.opt.modear != 0 && rtk.opt.arthres >= 1.0;
    let nbfix = if armode_on && (rtk.opt.thresar1 <= 0.0 || posvar <= rtk.opt.thresar1) {
        let nb0 = resamb_lambda(rtk);
        if std::env::var("ARBDBG").is_ok() && nb0 <= 0 && posvar < 0.01 {
            let nvsat = rtk
                .ssat
                .iter()
                .filter(|s| s.vsat.iter().any(|&v| v != 0))
                .count();
            let nfix2 = rtk.ssat.iter().filter(|s| s.fix.contains(&2)).count();
            eprintln!(
                "ARBDBG t={:.1} nb0={} ratio={:.2} nvsat={} nfix2={} posvar={:.5}",
                time.sec as f64 + time.frac,
                nb0,
                rtk.ratio,
                nvsat,
                nfix2,
                posvar
            );
        }
        if nb0 > 1 || rtk.opt.armaxdelsat == 0 {
            nb0
        } else {
            // fidelity: upstream PAR — after each round with no passing trial,
            // permanently exclude the trial satellite that produced the best
            // ratio and retry with one additional exclusion. Failed individual
            // trials restore their own pre-trial vsat flags (#413). calpdop
            // gating is not ported (simplification on record).
            let mut cands: Vec<(usize, f64)> = input_rover
                .iter()
                .map(|obs| {
                    let si = obs.sat as usize - 1;
                    (si, rtk.ssat[si].azel[1])
                })
                .collect();
            cands.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            let mut result = nb0;
            let mut exsat: Option<usize> = None;
            let mut best_ratio = 0.0f64;
            'outer: for _l in 0..rtk.opt.armaxdelsat {
                for &(si, el) in &cands {
                    if el <= rtk.opt.elmaskar {
                        continue;
                    }
                    let invalid = rtk.ssat[si]
                        .vsat
                        .iter()
                        .zip(rtk.ssat[si].lock.iter())
                        .filter(|(&vs, &lock)| vs == 0 || lock <= 0)
                        .count();
                    if invalid > 1 {
                        continue;
                    }
                    let saved: Vec<u8> = rtk.ssat[si].vsat.to_vec();
                    for v in rtk.ssat[si].vsat.iter_mut() {
                        *v = 0;
                    }
                    let nb = resamb_lambda(rtk);
                    if nb > 1 {
                        result = nb;
                        break 'outer;
                    }
                    for (v, s0) in rtk.ssat[si].vsat.iter_mut().zip(saved.iter()) {
                        *v = *s0;
                    }
                    if best_ratio < rtk.ratio {
                        exsat = Some(si);
                        best_ratio = rtk.ratio;
                    }
                }
                let Some(si) = exsat else {
                    break;
                };
                for v in rtk.ssat[si].vsat.iter_mut() {
                    *v = 0;
                }
            }
            result
        }
    } else {
        rtk.ratio = 0.0;
        0
    };
    // fidelity: upstream accepts a fixed solution only when manage_amb_LAMBDA
    // returns more than one DD pair, then recomputes measurement residuals at xa.
    // That recompute is unconditional in conventional RTK (not tied to the
    // optional Rust/VRS chi gate) because it also owns the exported resp/resc state.
    let mut fixed = nbfix > 1;
    let mut vrs_fixed_chi: Option<f64> = None;
    if fixed {
        if let Some((v2, h2, r2, nv2, _nb2, vflg2)) = fixed_postfit_ddres(
            rtk,
            rover,
            base,
            &rs,
            &dts,
            &y,
            &e,
            &azel,
            &freq,
            &sat,
            &iu,
            &ir,
            ns,
            dte,
            &excluded_refs,
        ) {
            if rtk.opt.mode == 12 {
                /* fidelity: upstream VRS validates the fixed solution through
                 * filter2/residual_test with the float covariance. maxinno_ext[3]
                 * gates fix-and-hold and maxinno_ext[4] gates SOLQ_FIX. */
                // fidelity: upstream calls the fixed-solution ddres with
                // H=NULL and reuses the postfit-float design matrix in filter2.
                vrs_fixed_chi = filter2_validate(rtk, &xp, &pp, &h, &v2, &r2, NX, nv2, &vflg2);
                fixed = vrs_fixed_chi.is_some_and(|chi| chi < rtk.opt.maxinno_ext[4]);
                if !fixed {
                    rtk.ratio = 0.0;
                }
            } else {
                if nv2 >= 1 && !valpos(&v2, &r2, nv2, 4.0) {
                    fixed = false;
                }
                if fixed && rtk.opt.fixchi > 0.0 {
                    /* conventional RTK has no upstream fixchi consumer; this
                     * optional Rust/VRS-era gate remains for non-mode12 tests. */
                    let mut vv = 0.0;
                    let mut cnt = 0usize;
                    for i in 0..nv2 {
                        let ty = (vflg2[i] >> 4) & 0xf;
                        if ty != 0 {
                            continue;
                        }
                        let sat2 = ((vflg2[i] >> 8) & 0xff) as usize;
                        let frq = (vflg2[i] & 0xf) as usize;
                        if sat2 == 0 || sat2 > MAXSAT || rtk.ssat[sat2 - 1].vsat[frq] == 0 {
                            continue;
                        }
                        let mut q = r2[i + i * nv2];
                        for a in 0..NX {
                            let ha = h2[a + i * NX];
                            if ha == 0.0 {
                                continue;
                            }
                            for b in 0..NX {
                                let hb = h2[b + i * NX];
                                if hb != 0.0 {
                                    q += ha * pp[a + b * NX] * hb;
                                }
                            }
                        }
                        if q > 0.0 {
                            vv += v2[i] * v2[i] / q;
                            cnt += 1;
                        }
                    }
                    let np = if rtk.opt.dynamics { 9 } else { 3 };
                    if cnt > np {
                        let dof = (cnt - np - 1).min(99);
                        let chi = vv / CHISQR[dof];
                        if chi >= rtk.opt.fixchi {
                            fixed = false;
                            rtk.ratio = 0.0;
                        }
                    }
                }
            }
        } else {
            fixed = false;
        }
    }
    // fidelity: upstream continuous-fix counter — increment only after the
    // fixed-solution validation passes, and reset on every non-fixed epoch that
    // reaches the relpos solution epilogue. nfix is the input to fix-and-hold.
    let hold_chi_pass = if rtk.opt.mode == 12 {
        vrs_fixed_chi.is_some_and(|chi| chi < rtk.opt.maxinno_ext[3])
    } else {
        fixed
    };
    if hold_chi_pass {
        rtk.nfix += 1;
    } else {
        rtk.nfix = 0;
    }
    // fidelity: upstream fix-and-hold — after validation passes and nfix
    // reaches minfix, pin fixed ambiguities as DD pseudo-measurements
    // (mrtk_rtkpos.c:2173-2176); fix flags advance 2->3 per held satellite
    if hold_chi_pass && rtk.opt.fixhold && rtk.nfix as i32 >= rtk.opt.minfix {
        /* fidelity: upstream VRS holdamb collects every constellation/frequency
         * constraint against the same pre-hold x/xa and applies one combined
         * filter update. Per-group sequential updates recompute innovations
         * against an already-constrained state and are not byte-faithful. */
        let xa_snapshot = rtk.xa.clone();
        let x_snapshot = rtk.x.clone();
        let mut constraints = Vec::new();
        for group in 0..6 {
            for f in 0..nf {
                let mut index: Vec<usize> = Vec::new();
                for si in 0..MAXSAT {
                    if !test_sysbit(rtk.ssat[si].sys, group)
                        || rtk.ssat[si].fix[f] != 2
                        || rtk.ssat[si].azel[1] < rtk.opt.elmaskhold
                        || rtk.ssat[si].vsat[f] == 0
                    {
                        continue;
                    }
                    index.push(ib((si + 1) as i32, f));
                }
                for &bi in &index {
                    let si = (bi - NR) % MAXSAT;
                    rtk.ssat[si].fix[f] = 3;
                }
                if index.len() >= 2 {
                    for &bi in index.iter().skip(1) {
                        constraints.push((
                            index[0],
                            bi,
                            (xa_snapshot[index[0]] - xa_snapshot[bi])
                                - (x_snapshot[index[0]] - x_snapshot[bi]),
                        ));
                    }
                }
            }
        }
        let nv = constraints.len();
        if nv > 0 {
            let mut v = vec![0.0; nv];
            let mut h = vec![0.0; NX * nv];
            for (row, &(iref, isat, innov)) in constraints.iter().enumerate() {
                v[row] = innov;
                h[iref + row * NX] = 1.0;
                h[isat + row * NX] = -1.0;
            }
            let var = if rtk.opt.varholdamb > 0.0 && rtk.opt.varholdamb.is_finite() {
                rtk.opt.varholdamb
            } else {
                0.001
            };
            let mut r = vec![0.0; nv * nv];
            for row in 0..nv {
                r[row + row * nv] = var;
            }
            crate::holdamb::kalman_update(&mut rtk.x, &mut rtk.p, &h, &v, &r, NX, nv);
        }
    }
    let rr = if fixed {
        [rtk.xa[0], rtk.xa[1], rtk.xa[2]]
    } else {
        [rtk.x[0], rtk.x[1], rtk.x[2]]
    };
    // fidelity: relpos solution covariance — fixed epochs read Pa, other
    // epochs read P; upstream stores through sol_t::qr as float.
    let cov = if fixed { &rtk.pa } else { &rtk.p };
    // fidelity: fixed Pa is stored with upstream leading dimension na=NR;
    // float P uses nx=NX. The backing vectors share the same NX² allocation.
    let ld = if fixed { NR } else { NX };
    rtk.sol_qr = [
        cov[0] as f32 as f64,
        cov[1 + ld] as f32 as f64,
        cov[2 + 2 * ld] as f32 as f64,
        cov[1] as f32 as f64,
        cov[1 + 2 * ld] as f32 as f64,
        cov[2] as f32 as f64,
    ];
    if fixed {
        sol_stat = 1;
    }
    rtk.sol_stat = sol_stat;
    relpos_ssat_epilogue(rtk, input_rover, input_base, rover, &sat, &iu);
    // fidelity: upstream rtkpos computes the rover/base differential age only
    // on the conventional-RTK path. PMODE_VRS_RTK returns through relposvrs
    // before that assignment, so the SPP-initialized zero age survives.
    if rtk.opt.mode != 12 {
        rtk.sol_age = rover[0].time.timediff(&base[0].time);
    }
    Some((rr, fixed))
}

/// fidelity: valpos — chi-square validation of residuals
fn valpos(_v: &[f64], _r: &[f64], _nv: usize, _thres: f64) -> bool {
    // fidelity: upstream valpos never rejects — it logs any large post-fit
    // residual but unconditionally returns stat=1 (mrtk_rtkpos.c:1993-2014).
    true
}

#[cfg(test)]
mod tests {
    use super::{
        count_cycle_slips, detslp_code, detslp_dop, detslp_gf, detslp_gf_vrs, detslp_ll_vrs, ib,
        intpres, process_epoch, satposs_rtk, save_phase_memory, udbias, upstream_sol_ratio,
        vrs_selfreqpair, vrs_zdres_pair_mask, zdres, zdres_sat, Rtk, RtkOptions, RtkSppSeed,
        RtkSppSeedSat, NFREQ,
    };

    fn one_obs() -> mrtk_io::rinex_obs::Obs {
        mrtk_io::rinex_obs::Obs {
            time: mrtk_core::time::Gtime::default(),
            sat: 1,
            l: [0.0; mrtk_io::rinex_obs::NOBSSLOT],
            p: [0.0; mrtk_io::rinex_obs::NOBSSLOT],
            d: [0.0; mrtk_io::rinex_obs::NOBSSLOT],
            snr: [0.0; mrtk_io::rinex_obs::NOBSSLOT],
            lli: [0; mrtk_io::rinex_obs::NOBSSLOT],
            code: [0; mrtk_io::rinex_obs::NOBSSLOT],
            rcv: 1,
            facility: 0,
        }
    }

    fn run_udbias_with_modear(modear: i32, slip: u8, rejc: u8, observed: bool) -> (f64, i32) {
        let mut opt = RtkOptions::default();
        opt.modear = modear;
        opt.minlock = 7;
        let mut rtk = Rtk::new([0.0; 3], opt);
        let j = ib(1, 0);
        rtk.x[j] = 12.5;
        rtk.ssat[0].slip[0] = slip;
        rtk.ssat[0].rejc[0] = rejc;
        let rover_o = one_obs();
        let base_o = one_obs();
        let rover = vec![&rover_o];
        let base = vec![&base_o];
        let sat = [1];
        let iu = [0usize];
        let ir = [0usize];
        if observed {
            udbias(&mut rtk, 1.0, &rover, &base, &sat, &iu, &ir, 1);
        } else {
            udbias(&mut rtk, 1.0, &[], &[], &[], &[], &[], 0);
        }
        (rtk.x[j], rtk.ssat[0].lock[0])
    }

    fn gf_obs_pair(sd_l1: f64, sd_l2: f64) -> (mrtk_io::rinex_obs::Obs, mrtk_io::rinex_obs::Obs) {
        let mut rover = one_obs();
        let mut base = one_obs();
        base.l[0] = 10_000.0;
        base.l[1] = 20_000.0;
        rover.code[0] = (b'1' as u16) << 8 | b'C' as u16;
        rover.code[1] = (b'2' as u16) << 8 | b'W' as u16;
        base.code = rover.code;
        rover.l[0] = base.l[0] + sd_l1;
        rover.l[1] = base.l[1] + sd_l2;
        (rover, base)
    }

    fn packed_code(s: &str) -> u16 {
        let b = s.as_bytes();
        (b[0] as u16) << 8 | b[1] as u16
    }

    #[test]
    fn vrs_selfreqpair_posopt_variants_match_upstream() {
        let mut opt = RtkOptions::default();
        let mut obs = one_obs();
        obs.l[1] = 1.0;
        obs.p[1] = 1.0;
        obs.l[2] = 1.0;
        obs.p[2] = 1.0;

        opt.posopt[10] = 1;
        assert_eq!(
            vrs_selfreqpair(&opt, &obs),
            0,
            "l1 consumes no secondary slot"
        );
        opt.posopt[10] = 4;
        assert_eq!(
            vrs_selfreqpair(&opt, &obs),
            3,
            "l1+l2+l5 consumes both secondary slots"
        );
        opt.posopt[10] = 3;
        assert_eq!(
            vrs_selfreqpair(&opt, &obs),
            2,
            "l1+l5 consumes slot2 even when l2 exists"
        );
        opt.posopt[10] = 5;
        assert_eq!(
            vrs_selfreqpair(&opt, &obs),
            2,
            "l1+l5(l2) consumes complete slot2"
        );
        obs.p[2] = 0.0;
        assert_eq!(
            vrs_selfreqpair(&opt, &obs),
            1,
            "l1+l5(l2) falls back to slot1 when slot2 lacks phase or code"
        );
        obs.p[2] = 1.0;

        opt.posopt[10] = 2;
        assert_eq!(
            vrs_selfreqpair(&opt, &obs),
            1,
            "l1+l2 consumes slot1 when present"
        );
        obs.l[1] = 0.0;
        obs.p[1] = 0.0;
        assert_eq!(
            vrs_selfreqpair(&opt, &obs),
            0,
            "explicit l1+l2 has no implicit fallback"
        );
    }

    #[test]
    fn vrs_selfreqpair_qzss_uses_qzs_frequency_independently() {
        let mut opt = RtkOptions::default();
        opt.posopt[10] = 3;
        opt.posopt[12] = 2;
        let mut qzs = one_obs();
        qzs.sat = 96; // J01 in the internal satellite numbering
        qzs.l[1] = 1.0;
        qzs.l[2] = 1.0;
        assert_eq!(
            vrs_selfreqpair(&opt, &qzs),
            1,
            "QZSS follows qzs_frequency rather than gps_frequency"
        );
        opt.posopt[12] = 3;
        assert_eq!(vrs_selfreqpair(&opt, &qzs), 2);
    }

    #[test]
    fn vrs_galileo_slot1_fallback_is_zdres_only() {
        let opt = RtkOptions::default();
        let mut gal = one_obs();
        gal.sat = 60; // E01 in the internal satellite numbering
        gal.l[1] = 1.0;
        assert_eq!(vrs_selfreqpair(&opt, &gal), 0);
        assert_eq!(
            vrs_zdres_pair_mask(&opt, &gal),
            1,
            "upstream zdres_sat alone falls back to a slot1 Galileo observation"
        );
        gal.l[2] = 1.0;
        assert_eq!(vrs_selfreqpair(&opt, &gal), 2);
        assert_eq!(vrs_zdres_pair_mask(&opt, &gal), 2);
    }

    #[test]
    fn vrs_gf_l1l5_marks_l1_and_l5_only_after_memory_seed() {
        let mut opt = RtkOptions::default();
        opt.thresslip = 0.05;
        opt.nf = 3;
        let mut rtk = Rtk::new([0.0; 3], opt);
        let mut obs = one_obs();
        obs.code[0] = packed_code("1C");
        obs.code[2] = packed_code("5X");
        obs.l[0] = 100_000.0;
        obs.l[2] = 120_000.0;
        let rover = [&obs];
        detslp_gf_vrs(&mut rtk, &rover);
        assert_ne!(rtk.ssat[0].gf[1], 0.0, "first epoch seeds L1-L5 memory");
        assert_eq!(rtk.ssat[0].slip[0] & 1, 0);
        assert_eq!(rtk.ssat[0].slip[2] & 1, 0);

        let mut jumped = obs;
        jumped.l[2] += 1.0;
        let rover = [&jumped];
        detslp_gf_vrs(&mut rtk, &rover);
        assert_eq!(rtk.ssat[0].slip[0] & 1, 1, "L1-L5 jump marks L1");
        assert_eq!(rtk.ssat[0].slip[2] & 1, 1, "L1-L5 jump marks L5");
        assert_eq!(
            rtk.ssat[0].slip[1] & 1,
            0,
            "L2 is not part of this detector"
        );
    }

    #[test]
    fn vrs_gf_threshold_zero_disables_detector_before_memory_seed() {
        let mut opt = RtkOptions::default();
        opt.thresslip = 0.0;
        opt.nf = 3;
        let mut rtk = Rtk::new([0.0; 3], opt);
        let mut obs = one_obs();
        obs.l[0] = 100_000.0;
        obs.l[1] = 80_000.0;
        obs.l[2] = 120_000.0;
        let rover = [&obs];
        detslp_gf_vrs(&mut rtk, &rover);
        assert_eq!(
            rtk.ssat[0].gf, [0.0; 2],
            "upstream returns before seeding GF memory"
        );
        assert_eq!(rtk.ssat[0].slip, [0; NFREQ]);
    }

    #[test]
    fn vrs_backward_lli_uses_previous_low_bit_with_current_halfcycle() {
        let mut rtk = Rtk::new([0.0; 3], RtkOptions::default());
        let mut obs = one_obs();
        obs.l[0] = 100_000.0;
        obs.lli[0] = 0;
        rtk.ssat[0].slip[0] = 1;
        let rover = [&obs];
        detslp_ll_vrs(&mut rtk, &rover, -1.0);
        assert_eq!(
            rtk.ssat[0].slip[0] & 1,
            1,
            "backward processing triggers on the previously stored LLI slip bit"
        );

        rtk.ssat[0].slip[0] = 0;
        obs.lli[0] = 2;
        let rover = [&obs];
        detslp_ll_vrs(&mut rtk, &rover, -1.0);
        assert_eq!(
            rtk.ssat[0].slip[0] & 1,
            1,
            "the current half-cycle bit still triggers in backward processing"
        );

        rtk.ssat[0].slip[0] = 1;
        obs.lli[0] = 0;
        let rover = [&obs];
        detslp_ll_vrs(&mut rtk, &rover, 1.0);
        assert_eq!(
            rtk.ssat[0].slip[0] & 3,
            0,
            "forward processing uses only the current LLI bits"
        );
    }

    #[test]
    fn detslp_dop_removes_mean_clock_jump_before_flagging() {
        let mut opt = RtkOptions::default();
        opt.thresdop = 0.1;
        let mut rtk = Rtk::new([0.0; 3], opt);
        let mut owned = Vec::new();
        for n in 0..5 {
            let sat = n + 1;
            let mut obs = one_obs();
            obs.sat = sat;
            obs.time.sec = 1;
            let jump = if sat == 5 { 0.25 } else { 0.0 };
            obs.l[0] = 1_000.0 + 10.0 + jump;
            obs.d[0] = -10.0;
            rtk.ssat[sat as usize - 1].ph[0][0] = 1_000.0;
            rtk.ssat[sat as usize - 1].pt[0][0] = 0.0;
            owned.push(obs);
        }
        let obs: Vec<&mrtk_io::rinex_obs::Obs> = owned.iter().collect();
        let ix: Vec<usize> = (0..obs.len()).collect();
        detslp_dop(&mut rtk, &obs, &ix, 1);
        for sat in 1..=4 {
            assert_eq!(
                rtk.ssat[sat - 1].slip[0] & 1,
                0,
                "ordinary satellites must not inherit the common clock jump"
            );
        }
        assert_eq!(
            rtk.ssat[4].slip[0] & 1,
            1,
            "only the jumping satellite slips"
        );
    }

    #[test]
    fn save_phase_memory_includes_unpaired_rover_and_base_observations() {
        let mut rtk = Rtk::new([0.0; 3], RtkOptions::default());
        let mut rover_o = one_obs();
        let mut base_o = one_obs();
        rover_o.time.sec = 5;
        rover_o.l[0] = 123.25;
        base_o.sat = 27;
        base_o.time.sec = 5;
        base_o.l[0] = -456.5;
        let rover = vec![&rover_o];
        let base = vec![&base_o];
        save_phase_memory(&mut rtk, &rover, &base);
        assert_eq!(rtk.ssat[0].ph[0][0], 123.25);
        assert_eq!(rtk.ssat[0].pt[0][0], 5.0);
        assert_eq!(rtk.ssat[26].ph[1][0], -456.5);
        assert_eq!(rtk.ssat[26].pt[1][0], 5.0);
    }

    #[test]
    fn detslp_code_tracks_code_changes_per_receiver() {
        let mut rtk = Rtk::new([0.0; 3], RtkOptions::default());
        let mut obs = one_obs();
        obs.code[0] = packed_code("1C");
        detslp_code(&mut rtk, &obs, 1);
        assert_eq!(rtk.ssat[0].slip[0] & 1, 0, "first code only seeds memory");
        assert_eq!(rtk.ssat[0].codeprev[0][0], packed_code("1C"));

        obs.code[0] = packed_code("1S");
        detslp_code(&mut rtk, &obs, 1);
        assert_eq!(
            rtk.ssat[0].slip[0] & 1,
            1,
            "C1C-style tracking switch is a phase slip"
        );
        assert_eq!(rtk.ssat[0].codeprev[0][0], packed_code("1S"));

        rtk.ssat[0].slip[0] &= !1;
        obs.code[0] = 0;
        detslp_code(&mut rtk, &obs, 1);
        assert_eq!(
            rtk.ssat[0].slip[0] & 1,
            0,
            "missing code neither slips nor erases memory"
        );
        assert_eq!(rtk.ssat[0].codeprev[0][0], packed_code("1S"));

        obs.code[0] = packed_code("1C");
        detslp_code(&mut rtk, &obs, 2);
        assert_eq!(
            rtk.ssat[0].slip[0] & 1,
            0,
            "base receiver has independent first-seed memory"
        );
        assert_eq!(rtk.ssat[0].codeprev[0][1], packed_code("1C"));
    }

    #[test]
    fn detslp_gf_uses_single_difference_phase_memory() {
        let mut opt = RtkOptions::default();
        opt.thresslip = 0.05;
        let mut rtk = Rtk::new([0.0; 3], opt);
        let (rover, base) = gf_obs_pair(1.0, 2.0);
        detslp_gf(&mut rtk, &rover, &base, 1);
        assert_eq!(
            rtk.ssat[0].slip[0] & 1,
            0,
            "first epoch only seeds GF memory"
        );
        assert!(
            (rtk.ssat[0].gf[0] - -0.2981267540507716).abs() < 1e-12,
            "matches the upstream b9bf direct-include probe seed memory"
        );

        let (rover, base) = gf_obs_pair(2.0, 2.0);
        detslp_gf(&mut rtk, &rover, &base, 1);
        assert!(
            (rtk.ssat[0].gf[0] - -0.10783308125240676).abs() < 1e-12,
            "matches the upstream b9bf direct-include probe after the jump"
        );
        assert_eq!(rtk.ssat[0].slip[0] & 1, 1, "one-cycle L1 jump must slip L1");
        assert_eq!(
            rtk.ssat[0].slip[1] & 1,
            1,
            "GF detector also marks the compared frequency"
        );
    }

    #[test]
    fn detslp_gf_uses_qzss_slot_frequency() {
        let mut opt = RtkOptions::default();
        opt.thresslip = 0.05;
        let mut rtk = Rtk::new([0.0; 3], opt);
        let (mut rover, mut base) = gf_obs_pair(1.0, 2.0);
        rover.sat = 96;
        base.sat = 96;
        rover.code[1] = (b'5' as u16) << 8 | b'X' as u16; // QZSS default slot1 is L5, not L2
        base.code[1] = rover.code[1];
        detslp_gf(&mut rtk, &rover, &base, 96);
        assert!(
            (rtk.ssat[95].gf[0] - -0.31936242478334287).abs() < 1e-12,
            "matches the upstream b9bf direct-include QZSS probe"
        );
    }

    #[test]
    fn armode_inst_resets_bias_and_bypasses_slip_reset() {
        /* with no current satellite the phase-code coherency loop cannot mask
        persistence: the first all-satellite reset pass is isolated directly */
        assert_eq!(
            run_udbias_with_modear(2, 0, 0, false).0,
            0.0,
            "instantaneous AR drops the prior bias every epoch"
        );
        assert_ne!(
            run_udbias_with_modear(1, 0, 0, false).0,
            0.0,
            "continuous AR keeps the prior bias absent an outage/slip"
        );
        assert_eq!(
            run_udbias_with_modear(2, 1, 2, true).1,
            0,
            "instantaneous AR bypasses slip/rejc lock reset because the bias was already reset"
        );
    }

    #[test]
    fn intpres_interpolates_previous_base_residuals_without_refreshing_memory() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/rinex3");
        let base = mrtk_io::rinex2_obs::read_rinex2_obs(&dir.join("30400920.05o")).unwrap();
        let nav = mrtk_io::rinex2_nav::read_rinex2_nav(&dir.join("07590920.05n")).unwrap();
        let mut times = Vec::new();
        for obs in &base {
            if times
                .last()
                .is_none_or(|&t: &mrtk_core::time::Gtime| obs.time.timediff(&t).abs() > 0.001)
            {
                times.push(obs.time);
            }
            if times.len() == 2 {
                break;
            }
        }
        assert_eq!(times.len(), 2);
        let prev: Vec<_> = base
            .iter()
            .filter(|o| o.time.timediff(&times[0]).abs() < 0.001)
            .cloned()
            .collect();
        let cur: Vec<_> = base
            .iter()
            .filter(|o| o.time.timediff(&times[1]).abs() < 0.001)
            .cloned()
            .collect();
        let text = std::fs::read_to_string(dir.join("30400920.05o")).unwrap();
        let mut rb = [0.0; 3];
        for line in text.lines() {
            if line.contains("APPROX POSITION XYZ") {
                for (i, x) in rb.iter_mut().enumerate() {
                    *x = line[i * 14..(i * 14 + 14).min(line.len())]
                        .trim()
                        .parse()
                        .unwrap();
                }
                break;
            }
        }
        let mut opt = RtkOptions::default();
        opt.intpref = true;
        let mut rtk = Rtk::new(rb, opt);
        rtk.intpres_obsb = prev.clone();
        let cur_refs: Vec<&mrtk_io::rinex_obs::Obs> = cur.iter().collect();
        let prev_refs: Vec<&mrtk_io::rinex_obs::Obs> = prev.iter().collect();
        let time = times[0].timeadd(15.0);
        let nf = super::active_nf(&rtk.opt);
        let residuals = |rtk: &Rtk,
                         time: mrtk_core::time::Gtime,
                         obs: &[&mrtk_io::rinex_obs::Obs]|
         -> (Vec<f64>, Vec<f64>) {
            let satpos = satposs_rtk(time, obs, &nav);
            let mut rs = vec![0.0; obs.len() * 6];
            let mut dts = vec![0.0; obs.len() * 2];
            for (i, sp) in satpos.iter().enumerate() {
                if sp.0 {
                    rs[i * 6..i * 6 + 3].copy_from_slice(&sp.1);
                    dts[i * 2] = sp.2;
                }
            }
            let mut y = vec![0.0; obs.len() * nf * 2];
            let mut e = vec![0.0; obs.len() * 3];
            let mut azel = vec![0.0; obs.len() * 2];
            let mut freq = vec![0.0; obs.len() * nf];
            assert!(zdres(
                obs, &rs, &dts, &rtk.rb, &mut y, &mut e, &mut azel, &mut freq, 1, &rtk.opt, None,
            ));
            (y, freq)
        };
        let (ycur0, _) = residuals(&rtk, time, &cur_refs);
        let (yprev, _) = residuals(&rtk, time, &prev_refs);
        let mut ycur = ycur0.clone();
        let tt = time.timediff(&cur[0].time);
        let ttb = time.timediff(&prev[0].time);
        let dt = intpres(time, &cur_refs, &nav, &mut rtk, &mut ycur);
        assert_eq!(
            dt, tt,
            "at the exact midpoint upstream returns tt because the comparison is strict"
        );
        assert!((dt + 15.0).abs() < 1e-9);
        assert!(tt < 0.0 && ttb > 0.0);
        let mut checked = 0usize;
        for (i, co) in cur.iter().enumerate() {
            let Some(j) = prev.iter().position(|po| po.sat == co.sat) else {
                continue;
            };
            for k in 0..nf * 2 {
                let a = ycur0[i * nf * 2 + k];
                let b = yprev[j * nf * 2 + k];
                let got = ycur[i * nf * 2 + k];
                if a == 0.0 || b == 0.0 {
                    assert_eq!(got, 0.0);
                } else {
                    let want = (ttb * a - tt * b) / (ttb - tt);
                    assert!(
                        (got - want).abs() < 1e-9,
                        "sat{} row{k}: got{got} want{want}",
                        co.sat
                    );
                    checked += 1;
                }
            }
        }
        assert!(
            checked > 0,
            "fixture must contain interpolable residual rows"
        );
        assert_eq!(
            rtk.intpres_obsb[0].time.timediff(&prev[0].time).abs(),
            0.0,
            "upstream interpolation does not refresh previous-reference memory"
        );
    }

    #[test]
    fn upstream_sol_ratio_floats_and_caps() {
        let raw = 213.85047386777927f64;
        assert_eq!(upstream_sol_ratio(1.0, raw), raw as f32 as f64);
        assert_eq!(upstream_sol_ratio(2.0, 2000.0), 999.9f32 as f64);
        assert_eq!(upstream_sol_ratio(0.0, 1.0), 0.0);
    }

    #[test]
    fn zdres_sat_applies_receiver_side_snrmask_per_frequency() {
        /* fidelity: zdres_sat #479 — relative RTK tests the rover or base
        receiver mask using the actual frequency index. */
        let obs = mrtk_io::rinex_obs::Obs {
            time: mrtk_core::time::Gtime::default(),
            sat: 1,
            l: [
                22_000_000.0,
                17_000_000.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            ],
            p: [
                21_000_000.0,
                21_100_000.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            ],
            d: [0.0; mrtk_io::rinex_obs::NOBSSLOT],
            snr: [45.0, 20.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            lli: [0; mrtk_io::rinex_obs::NOBSSLOT],
            code: [0; mrtk_io::rinex_obs::NOBSSLOT],
            rcv: 1,
            facility: 0,
        };
        let mut opt = RtkOptions::default();
        opt.nf = NFREQ;
        opt.snrmask.ena[0] = true;
        opt.snrmask.mask[1] = [30.0; 9];
        let mut y = [0.0; NFREQ * 2];
        let mut freq = [0.0; NFREQ];
        zdres_sat(
            0,
            20_000_000.0,
            &obs,
            60.0f64.to_radians(),
            &[0.0; NFREQ],
            &opt,
            &mut y,
            &mut freq,
        );
        assert_ne!(y[0], 0.0, "L1 is above its zero-valued mask row");
        assert_eq!(y[1], 0.0, "L2 phase is masked by the slot-1 rover row");
        assert_ne!(y[NFREQ], 0.0);
        assert_eq!(y[NFREQ + 1], 0.0, "L2 code is masked with its phase");

        let mut yb = [0.0; NFREQ * 2];
        zdres_sat(
            1,
            20_000_000.0,
            &obs,
            60.0f64.to_radians(),
            &[0.0; NFREQ],
            &opt,
            &mut yb,
            &mut freq,
        );
        assert_ne!(
            yb[1], 0.0,
            "the rover-only mask must not mask the base receiver side"
        );
    }

    #[test]
    fn epilogue_slipc_counts_low_slip_bit_for_every_satellite_like_upstream() {
        let mut rtk = Rtk::new([0.0; 3], RtkOptions::default());
        rtk.ssat[0].slip[0] = 1;
        rtk.ssat[0].slip[1] = 2;
        rtk.ssat[1].slip[0] = 3;
        count_cycle_slips(&mut rtk);
        assert_eq!(rtk.ssat[0].slipc, [1, 0, 0]);
        assert_eq!(rtk.ssat[1].slipc, [1, 0, 0]);
        count_cycle_slips(&mut rtk);
        assert_eq!(rtk.ssat[0].slipc, [2, 0, 0]);
        assert_eq!(rtk.ssat[1].slipc, [2, 0, 0]);
    }

    #[test]
    fn consumed_spp_seed_transfers_valid_flags_and_primary_snr() {
        let mut rtk = Rtk::new([0.0; 3], RtkOptions::default());
        rtk.ssat[0].vs = true;
        rtk.ssat[0].snr[0] = 999;
        let seed = RtkSppSeed {
            sats: vec![
                RtkSppSeedSat::new(1, [0.2, 0.3], false, 12.345),
                RtkSppSeedSat::new(2, [0.4, 0.5], true, 45.0),
            ],
            ..RtkSppSeed::default()
        };
        let nav = mrtk_nav::Nav::default();
        let rover_obs = one_obs();
        let mut base_obs = one_obs();
        base_obs.sat = 3;
        base_obs.rcv = 2;
        let rover = [&rover_obs];
        let base = [&base_obs];
        let _ = process_epoch(
            &mut rtk,
            mrtk_core::time::Gtime::default(),
            &rover,
            &base,
            &nav,
            &seed,
        );
        assert!(!rtk.ssat[0].vs);
        assert_eq!(rtk.ssat[0].azel, [0.2, 0.3]);
        assert_eq!(rtk.ssat[0].snr[0], 12345);
        assert!(rtk.ssat[1].vs);
        assert_eq!(rtk.ssat[1].azel, [0.4, 0.5]);
        assert_eq!(rtk.ssat[1].snr[0], 45000);
    }
}
