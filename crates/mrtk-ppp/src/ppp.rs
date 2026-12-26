//! fidelity: mrtk_ppp.c core chain — udstate_ppp/ppp_res/filter iteration.

use mrtk_core::coord::{ecef2pos, geodist, satazel, CLIGHT};
#[cfg(not(feature = "lapack-ffi"))]
use mrtk_core::linalg::Mat;
use mrtk_core::time::Gtime;
use mrtk_io::rinex_obs::{Obs, NOBSSLOT};
use mrtk_io::sig::NFREQ as RINEX_NFREQ;
use mrtk_models::atmos::tropmodel;
use mrtk_nav::satpos::NavSys;

pub const NFREQ: usize = 2;
/// full constellation numbering space — fidelity: upstream nx=674 confirms
/// NC=7 NR=232 NB=2*221 at nf=2 est-ztd
pub const MAXSAT: usize = 221;
pub const NP: usize = 3;
/// per-system clock states — fidelity: NC(opt)=NSYS+1 layout order
/// gps,glo,gal,bds3,irn,qzs,bds2 matching upstream clk_index()
pub const NC: usize = 7;
pub const NT: usize = 1; // ztd base state; ESTG gradient states are appended dynamically
pub const NI: usize = MAXSAT;
pub const NR: usize = NP + NC + NT + NI;
pub const NX: usize = NR + MAXSAT * NFREQ;
/// additional north/east tropospheric-gradient states for TROPOPT_ESTG.
/// fidelity deviation: upstream places them at IT+1/IT+2 and shifts all later
/// state indices. Rust appends them after the bias states so existing NT=1
/// lanes keep their exact state layout; this permutation is algebraically
/// equivalent but not bit-layout-identical and is recorded in ledger/COVERAGE.
pub const NTG: usize = 2;

/// upstream positioning modes consumed by udpos_ppp.
pub const PMODE_PPP_KINEMA: i32 = 6;
pub const PMODE_PPP_STATIC: i32 = 7;
pub const PMODE_PPP_FIXED: i32 = 8;

/// upstream ionosphere options consumed by the PPP measurement model.
pub const IONOOPT_IFLC: i32 = 3;
pub const IONOOPT_EST: i32 = 4;

const VAR_POS: f64 = 60.0 * 60.0;
const VAR_CLK: f64 = 60.0 * 60.0;
const VAR_ZTD: f64 = 0.12 * 0.12;
const VAR_GRA: f64 = 0.01 * 0.01;
const VAR_ION: f64 = 60.0 * 60.0;
const VAR_BIAS: f64 = 60.0 * 60.0;
const FREQ1: f64 = 1.57542e9;
const MAX_ITER: usize = 8;
const MAXINNO: f64 = 30.0;
const THRES_REJECT: f64 = 4.0;

/// system clock-state index of a satellite — fidelity: clk_index() ordering
/// (GPS=0 GLO=1 GAL=2 BDS3=3 IRN=4 QZS=5 BDS2=6). the BDS2/BDS3 split follows
/// upstream satsys_bd2: configured PRNs are generation 2 (fidelity: bds_gen)
pub fn clk_index(sat: i32) -> usize {
    match mrtk_nav::satpos::satsys(sat).0 {
        NavSys::Glo => 1,
        NavSys::Gal => 2,
        NavSys::Cmp => {
            let (_, prn) = mrtk_nav::satpos::satsys(sat);
            if mrtk_nav::bds::is_bds2prn(prn) {
                6 // configured BDS-2
            } else {
                3 // BDS-3
            }
        }
        NavSys::Irn => 4,
        NavSys::Qzs => 5,
        _ => 0,
    }
}

#[inline]
pub fn ic(k: usize) -> usize {
    NP + k
}
#[inline]
pub fn it() -> usize {
    NP + NC
}
#[inline]
pub fn ii(sat: i32) -> usize {
    NP + NC + NT + (sat as usize) - 1
}
#[inline]
pub fn ib(sat: i32, f: usize) -> usize {
    NR + MAXSAT * f + (sat as usize) - 1
}
#[inline]
pub fn igrad_n() -> usize {
    NX
}
#[inline]
pub fn igrad_e() -> usize {
    NX + 1
}
#[inline]
fn nx_for_tropopt(tropopt: i32) -> usize {
    NX + if tropopt == 4 { NTG } else { 0 }
}

#[derive(Clone)]
pub struct PppOptions {
    pub elmin: f64,
    pub err: [f64; 8],
    pub eratio: [f64; 3],
    /// SSR/precise ephemeris variance weight — fidelity: opt.uraratio
    pub uraratio: f64,
    /// semi-codeless P(Y) code sigma factor — fidelity: opt.semicodeless_fact, default 1.0 (#616)
    pub semicodeless_fact: f64,
    pub prn: [f64; 6],
    /// AR ratio-test threshold and position-std gate — fidelity: opt.thresar[0..1],
    /// defaults 3.0/0.9999 per upstream prcopt_default
    pub thresar: [f64; 2],
    /// narrow-lane partial-AR iterations — fidelity: opt.armaxiter, default 1
    pub armaxiter: usize,
    /// elevation mask for AR satellite selection — fidelity: opt.elmaskar, default 0
    pub elmaskar: f64,
    /// enable PPP-AR integer resolution — upstream default modear=FIXHOLD passes the
    /// ARMODE_CONT gate, so AR is on by default in the reference pipeline
    pub ar: bool,
    /// AR system mask — fidelity: opt.arsys (pos2-arsys); 0 upstream means the
    /// navsys mask, resolved at solver construction
    pub arsys: i32,
    /// MADOCA-PPP L6D ionospheric correction constraints — fidelity: opt.ionocorr
    pub ionocorr: bool,
    /// PPP option string carrying -IONOCORR_* overrides — fidelity: opt.pppopt
    pub pppopt: String,
    /// correction source — fidelity subset: 1=IGS precise products, 3=MADOCA SSR.
    /// The existing postprocessing lane is IGS and remains the default.
    pub correction: i32,
    /// ionosphere option — fidelity subset: 3=iono-free LC, 4=uncombined estimation.
    /// IFLC uses the upstream measurement combination but keeps the wider Rust
    /// state allocation; unused iono/second-frequency bias states stay zero and
    /// are compacted out of the filter. Exact upstream NF=1/NI=0 contiguous
    /// state ordering remains a documented layout gap.
    pub ionoopt: i32,
    /// drop pseudoranges without both satellite and receiver OSB — upstream
    /// pos2-uncorrbias / positioning.ppp.drop_uncorrected_code.
    pub unbias: bool,
    /// upstream maxbiasdt gate for attempting the all-records fallback when no
    /// currently valid Bias-SINEX record exists.
    pub maxbiasdt: f64,
    /// per-solver signal plan — fidelity: opt.sigplan/nav.sigplan use in sat2freq
    pub sigplan: mrtk_io::sigplan::SigPlan,
    /// prefit innovation gate — fidelity: opt.maxinno
    pub maxinno: f64,
    /// geometry-free slip threshold — fidelity: opt.thresslip
    pub thresslip: f64,
    /// phase-bias outage expiry — fidelity: opt.maxout
    pub maxout: u32,
    /// Doppler-phase slip threshold in cycle/s, 0=off — fidelity: opt.thresdop
    pub thresdop: f64,
    /// satellite ephemeris/clock option — fidelity: opt.sateph
    pub sateph: i32,
    /// solid/pole tide receiver displacement enable — fidelity: opt.tidecorr != 0
    pub tidecorr: bool,
    /// upstream integer tidecorr mode; 1=solid only, other nonzero adds OTL+pole
    /// fidelity: opt.tidecorr (postpos previously flattened this to bool)
    pub tidecorr_mode: i32,
    /// phase windup correction — fidelity: opt.posopt[2] != 0
    pub phase_windup: bool,
    /// BLOCK-IIA eclipse exclusion — fidelity: opt.posopt[3] != 0
    pub exclude_eclipse: bool,
    /// satellite antenna PCO/PCV measurement correction — fidelity: opt.posopt[0] != 0
    pub satellite_pcv: bool,
    /// receiver antenna PCV component enable — fidelity: opt.posopt[1] != 0;
    /// receiver PCO applies whenever a receiver PCV is configured even if false
    pub receiver_pcv: bool,
    /// troposphere option — fidelity subset: 3=ZTD estimation, 4=ZTD+gradient
    /// estimation. Off/model-only PPP trop modes remain unsupported layout gaps.
    pub tropopt: i32,
    /// PPP positioning mode — fidelity: opt.mode consumed by udpos_ppp
    pub mode: i32,
    /// receiver dynamics enable — fidelity: opt.dynamics. The NP=9 dynamic
    /// state transition remains an upstream layout gap; false lanes are exact.
    pub dynamics: bool,
    /// fixed receiver position for PMODE_PPP_FIXED — fidelity: opt.ru
    pub ru: [f64; 3],
    /// rover/base SNR masks — fidelity: opt.snrmask consumed by corr_meas.
    /// upstream PPP passes frequency index 0 for every slot, so the L1 row
    /// governs all corrected PPP measurements.
    pub snrmask: mrtk_core::misc::SnrMask,
}

impl Default for PppOptions {
    fn default() -> Self {
        PppOptions {
            elmin: 15.0f64.to_radians(),
            err: [100.0, 0.003, 0.003, 0.0, 1.0, 0.0, 0.0, 0.0],
            eratio: [100.0, 100.0, 100.0],
            uraratio: 0.0,
            semicodeless_fact: 1.0,
            prn: [1e-4, 1e-3, 1e-4, 1e-1, 1e-2, 0.0],
            thresar: [3.0, 0.9999],
            armaxiter: 1,
            elmaskar: 0.0,
            ar: true,
            arsys: 0,
            ionocorr: false,
            pppopt: String::new(),
            correction: crate::ssr_meas::CORR_IGS,
            ionoopt: IONOOPT_EST,
            unbias: false,
            maxbiasdt: 0.0,
            sigplan: mrtk_io::sigplan::SigPlan::default_layout(),
            maxinno: MAXINNO,
            thresslip: 0.05,
            maxout: 5,
            thresdop: 0.0,
            sateph: 0,
            tidecorr: false,
            tidecorr_mode: 0,
            phase_windup: false,
            exclude_eclipse: false,
            satellite_pcv: false,
            receiver_pcv: false,
            tropopt: 3,
            mode: PMODE_PPP_KINEMA,
            dynamics: false,
            ru: [0.0; 3],
            snrmask: mrtk_core::misc::SnrMask::default(),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct PppSsat {
    /// valid single flag from the epoch's SPP seed (fidelity: ssat.vs). The
    /// standalone PPP constructor initializes this true because direct PPP
    /// callers have no separate ssat owner; realtime/post drivers overwrite it
    /// from pntpos every epoch.
    pub vs: bool,
    pub slip: [u8; NFREQ],
    pub lock: [i32; NFREQ],
    pub outc: [u32; NFREQ],
    pub vsat: [u8; NFREQ],
    /// residuals of pseudorange/carrier phase from the latest residual pass
    /// (fidelity: ssat.resp/resc; upstream does not clear them between passes)
    pub resp: [f64; NFREQ],
    pub resc: [f64; NFREQ],
    /// signal strength in upstream SNR_UNIT=0.001 dB-Hz units (fidelity: ssat.snr)
    pub snr: [u16; NFREQ],
    /// cumulative cycle-slip counter (fidelity: ssat.slipc)
    pub slipc: [u32; NFREQ],
    /// residual rejection counter, indexed upstream-style by measurement kind
    /// (0 phase, 1 code) rather than by frequency (fidelity: ssat.rejc writes)
    pub rejc: [u32; NFREQ],
    /// observation code used by the latest valid phase residual per receiver
    /// slot. Unlike the dual-frequency engine-state arrays, this status-only
    /// table spans NOBSSLOT so an IFLC higher-slot fallback can record its pair.
    pub code: [u8; NOBSSLOT],
    pub phw: f64,
    /// phase-derived iono delay memory for steering update (fidelity: ssat.ionc)
    pub ionc: f64,
    /// geometry-free phase memory per frequency pair (fidelity: ssat.gf)
    pub gf: [f64; NFREQ],
    /// geometry-free phase timestamp per frequency pair (fidelity: ssat.gft)
    pub gft: [Gtime; NFREQ],
    /// geometry-free phase rate of the previous long interval (fidelity: ssat.gfr)
    pub gfr: [f64; NFREQ],
    /// Melbourne-Wubbena combination memory (fidelity: ssat.mw)
    pub mw: f64,
    /// last azimuth/elevation copied from the epoch's SPP geometry
    /// (fidelity: ssat.azel). `azel_el` remains the process-noise elevation memory.
    pub azel: [f64; 2],
    /// elevation memory used by temporal process noise. Realtime refreshes it
    /// from the current SPP geometry before udstate; ppp_res also records the
    /// residual-generation elevation for standalone/post drivers.
    pub azel_el: f64,
    /// AR fix status per frequency, 0=float 1=WL-fixed 2=NL-fixed (fidelity: ssat.fix)
    pub fix: [u8; NFREQ],
    /// last SSR phase-bias discontinuity indicator per frequency (fidelity: ssat.discont)
    pub discont: [i32; NFREQ],
    /// previous resolved observation code per frequency (fidelity: ssat.codeprev[f][0])
    pub codeprev: [u8; NFREQ],
    /// previous phase time per frequency for Doppler-rate slip detection
    /// (fidelity: ssat.pt[0][f]; single-receiver PPP owns only the rcv1 row)
    pub pt: [Gtime; NFREQ],
    /// previous carrier phase per frequency in cycles for Doppler-rate slip
    /// detection (fidelity: ssat.ph[0][f])
    pub ph: [f64; NFREQ],
}

pub struct Ppp {
    /// GLONASS FDMA channel per satellite in upstream nav.glo_fcn units (frq+8; 0 unknown) — driver fills per epoch
    pub glo_fcn: [i32; MAXSAT],
    /// satellite OSB corrections in metres, stored NEGATED per upstream udsatcb/udsatpb
    /// so application is a plain add. key: (sat, [u8;3] code) — fidelity: nav->osb.scb/spb
    pub osb_code: Vec<(i32, [u8; 3], f64)>,
    pub osb_phase: Vec<(i32, [u8; 3], f64)>,
    /// strict Bias-SINEX store — fidelity subset of upstream nav/global biass
    /// after udbiass. When present this supersedes the legacy vectors above.
    pub bias_store: Option<mrtk_io::bias_sinex::Biass>,
    /// rover station name used for station-level receiver OSBs (upstream
    /// prcopt.staname auto-selected from the RINEX marker).
    pub staname: String,
    pub opt: PppOptions,
    pub x: Vec<f64>,
    pub p: Vec<f64>,
    pub xa: Vec<f64>,
    pub pa: Vec<f64>,
    pub tt: f64,
    /// clock-adjusted SPP solution time for this epoch (fidelity: rtk->sol.time)
    pub sol_time: Gtime,
    /// previous epoch time for tt computation (fidelity: rtkpos — tt = timediff(sol.time,
    /// prev_time), zero on the first epoch so no process noise is applied there)
    pub prev_time: Option<Gtime>,
    pub ssat: Vec<PppSsat>,
    /// previous solution covariance in upstream sol_t::qr order — fidelity:
    /// rtk->prev_qr, copied from the float-precision solution covariance each epoch
    pub prev_qr: [f64; 6],
    /// ERP table loaded from file-eopfile; upstream stores this in nav->erp
    /// and passes a non-null object to tidedisp even when the table is empty
    pub erp: Option<mrtk_io::erp::Erp>,
    /// satellite antenna PCVs selected for the processing epoch (fidelity: nav->pcvs)
    pub satpcv: Vec<Option<mrtk_models::antenna::Pcv>>,
    /// receiver antenna PCV selected for the rover (fidelity: opt.pcvr[0])
    pub rcv_pcv: Option<mrtk_models::antenna::Pcv>,
    /// receiver antenna delta in upstream ENU order (fidelity: opt.antdel[0])
    pub rcv_antdel: [f64; 3],
    /// per-epoch satellite PCO residual vectors, indexed exactly like the obs
    /// slice passed to ppp_epoch and then by ANTEX slot (fidelity: sat_pco)
    pub sat_pco: Option<Vec<[[f64; 3]; mrtk_io::sigplan::NFREQPCV]>>,
    /// last AR ratio-test value (fidelity: rtk->sol.ratio)
    pub ratio: f32,
    /// AR iterations used (fidelity: rtk->sol.age)
    pub age: f32,
}

fn initx(x: &mut [f64], p: &mut [f64], xi: f64, var: f64, i: usize) {
    x[i] = xi;
    let n = x.len();
    for j in 0..n {
        p[i + j * n] = if i == j { var } else { 0.0 };
        p[j + i * n] = if i == j { var } else { 0.0 };
    }
}

impl Ppp {
    /// satellite OSB correction lookup in metres (already negated at load — a plain add).
    /// fidelity: corr_meas osb_sel_code/osb_sel_phase application
    fn bias_candidates(
        entries: &[mrtk_io::bias_sinex::Bia],
        time: Gtime,
        maxbiasdt: f64,
    ) -> Vec<&mrtk_io::bias_sinex::Bia> {
        let cur: Vec<_> = entries
            .iter()
            .filter(|b| b.t0.timediff(&time) <= 0.0 && b.t1.timediff(&time) >= 0.0)
            .collect();
        if !cur.is_empty() {
            return cur;
        }
        /* fidelity: udbiass fallback mode=1 reloads every record when no
        currently valid record exists. The subsequent maxbiasdt comparison is
        against the update epoch, so maxbiasdt gates whether this fallback is
        attempted at all rather than measuring the record age. */
        if maxbiasdt > 0.0 {
            entries.iter().collect()
        } else {
            Vec::new()
        }
    }

    /// strict satellite OSB selection. fidelity: osb_sel_code — exact code,
    /// then the signal reference code, then the first product code in the same
    /// signal group. Values stored in Bias-SINEX are negated by udsatcb/udsatpb,
    /// so the consumer adds the returned correction. Upstream uses those copied
    /// values themselves as valid flags, so a zero-valued record is not selectable.
    pub fn osb_corr_strict(&self, sat: i32, code16: u16, phase: bool, time: Gtime) -> Option<f64> {
        let store = self.bias_store.as_ref()?;
        let idx = usize::try_from(sat - 1).ok()?;
        let entries = if phase {
            store.pb.get(idx)?
        } else {
            store.cb.get(idx)?
        };
        let code = crate::ssr_meas::packed_obs_code(code16);
        if code == 0 {
            return None;
        }
        let cand = Self::bias_candidates(entries, time, self.opt.maxbiasdt);
        if let Some(b) = cand
            .iter()
            .copied()
            .rfind(|b| b.code[0] == code)
            .filter(|b| b.val != 0.0)
        {
            return Some(-b.val);
        }
        let (navsys, _) = mrtk_nav::satpos::satsys(sat);
        let sys = match navsys {
            NavSys::Gps => mrtk_nav::has::SYS_GPS,
            NavSys::Gal => mrtk_nav::has::SYS_GAL,
            _ => mrtk_nav::has::SYS_NONE,
        };
        let sig = mrtk_nav::has::has_sel_biascode(sys, code);
        if sig == 0 {
            return None;
        }
        let mut chosen = cand
            .iter()
            .copied()
            .rfind(|b| b.code[0] == sig)
            .filter(|b| b.val != 0.0);
        let mut used = sig;
        if chosen.is_none() {
            for c in 1..=mrtk_io::bias_sinex::MAXCODE as u8 {
                if mrtk_nav::has::has_sel_biascode(sys, c) != sig {
                    continue;
                }
                chosen = cand
                    .iter()
                    .copied()
                    .rfind(|b| b.code[0] == c)
                    .filter(|b| b.val != 0.0);
                if chosen.is_some() {
                    used = c;
                    break;
                }
            }
        }
        let b = chosen?;
        osb_note_fallback(sat, code, used, phase);
        Some(-b.val)
    }

    /// strict receiver OSB selection. fidelity: corr_meas station branch —
    /// satellite-specific station OSB first, then system-wide station OSB,
    /// keyed by the original observation code (no signal fallback).
    pub fn osb_receiver_strict(&self, sat: i32, code16: u16, time: Gtime) -> Option<f64> {
        if self.staname.is_empty() {
            return None;
        }
        let store = self.bias_store.as_ref()?;
        let sta = store.sta.iter().find(|s| s.name == self.staname)?;
        let code = crate::ssr_meas::packed_obs_code(code16);
        if code == 0 {
            return None;
        }
        let satidx = usize::try_from(sat - 1).ok()?;
        if let Some(entries) = sta.satcb.get(satidx) {
            let cand = Self::bias_candidates(entries, time, self.opt.maxbiasdt);
            if let Some(b) = cand
                .iter()
                .copied()
                .rfind(|b| b.code[0] == code)
                .filter(|b| b.val != 0.0)
            {
                return Some(-b.val);
            }
        }
        let (navsys, _) = mrtk_nav::satpos::satsys(sat);
        let sysidx = match navsys {
            NavSys::Gps => 0,
            NavSys::Glo => 1,
            NavSys::Gal => 2,
            NavSys::Qzs => 3,
            NavSys::Cmp => 4,
            NavSys::Irn => 5,
            NavSys::Sbs => 6,
        };
        let entries = sta.syscb.get(sysidx)?;
        let cand = Self::bias_candidates(entries, time, self.opt.maxbiasdt);
        cand.iter()
            .copied()
            .rfind(|b| b.code[0] == code)
            .filter(|b| b.val != 0.0)
            .map(|b| -b.val)
    }

    /// legacy exact-match satellite OSB lane retained for call paths that have
    /// not yet been moved to the strict store. Returns None when absent.
    pub fn osb_corr_legacy(&self, sat: i32, code16: u16, phase: bool) -> Option<f64> {
        let tbl = if phase {
            &self.osb_phase
        } else {
            &self.osb_code
        };
        for &(s2, c2, b) in tbl.iter() {
            // osb code is 3 bytes (e.g. C1C); obs packs the two suffix chars (1C)
            if s2 == sat && c2[1] as u16 == (code16 >> 8) && c2[2] as u16 == (code16 & 0xff) {
                return Some(b);
            }
        }
        None
    }

    pub fn osb_corr(&self, sat: i32, code16: u16, phase: bool, time: Gtime) -> Option<f64> {
        if self.bias_store.is_some() {
            self.osb_corr_strict(sat, code16, phase, time)
        } else {
            self.osb_corr_legacy(sat, code16, phase)
        }
    }

    pub fn new(opt: PppOptions) -> Self {
        let nx = nx_for_tropopt(opt.tropopt);
        Ppp {
            glo_fcn: [0; MAXSAT],
            opt,
            x: vec![0.0; nx],
            p: vec![0.0; nx * nx],
            xa: vec![0.0; nx],
            pa: vec![0.0; nx * nx],
            tt: 0.0,
            sol_time: Gtime::default(),
            prev_time: None,
            osb_code: Vec::new(),
            osb_phase: Vec::new(),
            bias_store: None,
            staname: String::new(),
            ssat: {
                let mut ssat = vec![PppSsat::default(); MAXSAT];
                for ss in &mut ssat {
                    ss.vs = true;
                }
                ssat
            },
            prev_qr: [0.0; 6],
            erp: None,
            satpcv: vec![None; MAXSAT],
            rcv_pcv: None,
            rcv_antdel: [0.0; 3],
            sat_pco: None,
            ratio: 0.0,
            age: 0.0,
        }
    }
}

fn navsys_bits(sys: NavSys, sat: i32) -> u32 {
    use mrtk_io::sigplan::*;
    match sys {
        NavSys::Gps => SYS_GPS,
        NavSys::Glo => SYS_GLO,
        NavSys::Gal => SYS_GAL,
        NavSys::Qzs => SYS_QZS,
        NavSys::Sbs => SYS_SBS,
        NavSys::Cmp => {
            let (_, prn) = mrtk_nav::satpos::satsys(sat);
            if mrtk_nav::bds::is_bds2prn(prn) {
                SYS_BD2
            } else {
                SYS_CMP
            }
        }
        NavSys::Irn => SYS_IRN,
    }
}

/// per-ANTEX-slot satellite+receiver antenna range corrections for one
/// satellite in the current residual iteration. fidelity: ppp_res dants/dantr
/// assembly — sat_pco ECEF residuals projected onto line-of-sight, satellite
/// PCV at the current nadir angle, and receiver antmodel at current az/el.
fn antenna_corrections(
    ppp: &Ppp,
    sat: i32,
    rs: &[f64; 3],
    rr: &[f64; 3],
    e: &[f64; 3],
    azel: &[f64; 2],
    obs_index: usize,
) -> [f64; mrtk_io::sigplan::NFREQPCV] {
    use mrtk_io::sigplan::NFREQPCV;
    let mut out = [0.0; NFREQPCV];
    if ppp.opt.satellite_pcv {
        let mut pcv_var = [0.0; NFREQPCV];
        if let Some(pcv) = ppp
            .satpcv
            .get((sat - 1).max(0) as usize)
            .and_then(|v| v.as_ref())
        {
            pcv_var = mrtk_models::satant::satantpcv(rs, rr, pcv);
        }
        for k in 0..NFREQPCV {
            let pco = ppp
                .sat_pco
                .as_ref()
                .and_then(|rows| rows.get(obs_index))
                .map(|row| row[k])
                .unwrap_or([0.0; 3]);
            out[k] += e[0] * pco[0] + e[1] * pco[1] + e[2] * pco[2] + pcv_var[k];
        }
    }
    if let Some(pcvr) = ppp.rcv_pcv.as_ref() {
        let dantr =
            mrtk_models::antenna::antmodel(pcvr, &ppp.rcv_antdel, azel, ppp.opt.receiver_pcv);
        for k in 0..NFREQPCV {
            out[k] += dantr[k];
        }
    }
    out
}

/// once-per-process fallback diagnostic. fidelity: osb_note_fallback — stderr
/// and trace level 2 receive the same message once for each satellite,
/// observation code, and code/phase bias type.
fn osb_note_fallback(sat: i32, code: u8, used: u8, phase: bool) {
    static NOTED: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashSet<(i32, u8, bool)>>,
    > = std::sync::OnceLock::new();
    let set = NOTED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    if !set.lock().unwrap().insert((sat, code, phase)) {
        return;
    }
    let text = format!(
        "warning : Bias-SINEX has no {} bias {}{} for {}, the bias of {}{} is used\n",
        if phase { "phase" } else { "code" },
        if phase { "L" } else { "C" },
        mrtk_io::sigplan::code2obs(code),
        satid_str(sat),
        if phase { "L" } else { "C" },
        mrtk_io::sigplan::code2obs(used)
    );
    eprint!("{text}");
    mrtk_core::trace::trace(None, 2, &text);
}

/// corr_meas measurement construction for the uncombined PPP lane. The base
/// observation is converted to metres here; correction-source-specific bias and
/// drop semantics then either return the corrected measurement or mark it absent.
fn satid_str(sat: i32) -> String {
    let (sys, prn) = mrtk_nav::satpos::satsys(sat);
    let ch = match sys {
        NavSys::Gps => 'G',
        NavSys::Glo => 'R',
        NavSys::Gal => 'E',
        NavSys::Qzs => 'J',
        NavSys::Cmp => 'C',
        NavSys::Irn => 'I',
        NavSys::Sbs => 'S',
    };
    format!("{ch}{prn:02}")
}

fn corrected_measurement(
    ppp: &Ppp,
    o: &Obs,
    f: usize,
    el: f64,
    freq: f64,
    is_phase: bool,
    phw: f64,
    antenna_corr: f64,
    ssr: Option<&[mrtk_nav::has::Ssr]>,
) -> Option<f64> {
    if freq == 0.0 {
        return None;
    }
    // fidelity: corr_meas first requires both raw carrier and pseudorange in
    // the frequency slot; otherwise neither corrected measurement exists.
    if matches!(
        ppp.opt.correction,
        crate::ssr_meas::CORR_IGS
            | crate::ssr_meas::CORR_QZS_MADOCA
            | crate::ssr_meas::CORR_GAL_HAS
            | crate::ssr_meas::CORR_BDS_B2B
            | crate::ssr_meas::CORR_SOUTHPAN_PVS
    ) && (o.l[f] == 0.0 || o.p[f] == 0.0)
    {
        return None;
    }
    /* fidelity: corr_meas — the SNR gate runs before antenna/bias correction.
    upstream PPP passes frequency index 0 for every slot, so only the L1 mask
    row is consulted here even when the measurement itself is on another slot. */
    if mrtk_core::misc::testsnr(0, 0, el, o.snr[f], &ppp.opt.snrmask) {
        return None;
    }
    let sat = o.sat;
    let base = if is_phase {
        if o.l[f] == 0.0 {
            return None;
        }
        o.l[f] * CLIGHT / freq - antenna_corr - phw * CLIGHT / freq
    } else {
        if o.p[f] == 0.0 {
            return None;
        }
        o.p[f] - antenna_corr
    };
    if ppp.opt.correction == crate::ssr_meas::CORR_SOUTHPAN_PVS {
        /* fidelity: corr_meas CORR_SOUTHPAN_PVS — SouthPAN PVS broadcasts no
        code or phase biases: the DFMC clock refers to the GPS L1 C/A + L5 /
        Galileo E1 + E5a iono-free combination, and the float ambiguity
        absorbs the phase bias. The measurement passes through unmodified. */
        return Some(base);
    }
    if matches!(
        ppp.opt.correction,
        crate::ssr_meas::CORR_QZS_MADOCA
            | crate::ssr_meas::CORR_GAL_HAS
            | crate::ssr_meas::CORR_BDS_B2B
    ) {
        let table = ssr?;
        let idx = usize::try_from(sat - 1).ok()?;
        let rec = table.get(idx)?;
        let sys = mrtk_nav::satpos::satsys(sat).0;
        let code = crate::ssr_meas::packed_obs_code(o.code[f]);
        let corrected =
            crate::ssr_meas::corr_meas_ssr(rec, o.time, sys, code, base, base, ppp.opt.correction);
        return if is_phase { corrected.l } else { corrected.p };
    }
    if ppp.opt.correction != crate::ssr_meas::CORR_IGS {
        /* fidelity: the OSB/uncombined measurement model is entered only for
        CORR_IGS or CORR_IGS_RTS upstream. CORR_NONE instead has the separate
        GPS/GLO P1-C1/P2-C2 DCB lane, which remains a documented gap; never
        apply a Bias-SINEX product here merely because one was loaded.
        CORR_IGS_RTS is not yet represented in the Rust correction enum. */
        return Some(base);
    }
    let noosb = std::env::var("PPP_NOOSB").is_ok() || ppp.opt.ionoopt == IONOOPT_IFLC;
    if noosb {
        return Some(base);
    }
    if is_phase {
        /* fidelity: corr_meas — satellite phase OSB is applied when present;
        uncorrected phase measurements are retained even under unbias. */
        return Some(base + ppp.osb_corr(sat, o.code[f], true, o.time).unwrap_or(0.0));
    }
    let code = crate::ssr_meas::packed_obs_code(o.code[f]);
    if code == 0 {
        if ppp.opt.unbias {
            mrtk_core::trace::trace(
                None,
                4,
                &format!(
                    "corr_meas: {} invalid observation code. {}\n",
                    mrtk_core::time::time2str(o.time, 3),
                    satid_str(sat)
                ),
            );
            return None;
        }
        return Some(base);
    }
    let mut out = base;
    let mut valid_sat = false;
    if let Some(b) = ppp.osb_corr(sat, o.code[f], false, o.time) {
        out += b;
        valid_sat = true;
    }
    if ppp.opt.unbias && !valid_sat {
        mrtk_core::trace::trace(
            None,
            4,
            &format!(
                "corr_meas: {} satellite code bias does not exist. {} obscode=C{}\n",
                mrtk_core::time::time2str(o.time, 3),
                satid_str(sat),
                mrtk_io::sigplan::code2obs(code)
            ),
        );
        return None;
    }
    let mut valid_rcv = false;
    if let Some(b) = ppp.osb_receiver_strict(sat, o.code[f], o.time) {
        out += b;
        valid_rcv = true;
    }
    if ppp.opt.unbias && !valid_rcv {
        mrtk_core::trace::trace(
            None,
            4,
            &format!(
                "corr_meas: {} receiver code bias does not exist. {} obscode=C{}\n",
                mrtk_core::time::time2str(o.time, 3),
                satid_str(sat),
                mrtk_io::sigplan::code2obs(code)
            ),
        );
        return None;
    }
    Some(out)
}

/// Corrected iono-free phase/code pair. fidelity: corr_meas tail — slot 0 is
/// paired with slot 1, and IGS-product PPP falls back to the first populated
/// higher primary slot when the nominal second band is absent (#135). Extended
/// spill slots retain colliding codes but are not fallback candidates.
fn iflc_corrected_pair(
    ppp: &Ppp,
    sys: NavSys,
    sat: i32,
    o: &Obs,
    el: f64,
    antcorr: &[f64; NOBSSLOT],
    ssr: Option<&[mrtk_nav::has::Ssr]>,
    phw: f64,
) -> Option<(f64, f64, usize)> {
    let mut lcorr = [0.0; NOBSSLOT];
    let mut pcorr = [0.0; NOBSSLOT];
    let mut freq = [0.0; NOBSSLOT];
    let mut valid = [false; NOBSSLOT];
    for f in 0..RINEX_NFREQ {
        freq[f] = freq_of_obs(ppp, sys, sat, o, f);
        if freq[f] == 0.0 {
            continue;
        }
        let l = corrected_measurement(ppp, o, f, el, freq[f], true, phw, antcorr[f], ssr)
            .unwrap_or(0.0);
        let p = corrected_measurement(ppp, o, f, el, freq[f], false, 0.0, antcorr[f], ssr)
            .unwrap_or(0.0);
        lcorr[f] = l;
        pcorr[f] = p;
        valid[f] = l != 0.0 && p != 0.0;
    }
    let mut pair = 1usize;
    if !valid[pair] && ppp.opt.correction == crate::ssr_meas::CORR_IGS {
        // upstream scans primary slots below its build-time NFREQ=5; extended
        // spill slots are retention-only for this pairing path.
        for f in 2..RINEX_NFREQ {
            if valid[f] {
                pair = f;
                break;
            }
        }
    }
    if !valid[0] || !valid[pair] {
        return None;
    }
    // exact upstream operation order: squares are formed before the denominator.
    let c1 = (freq[0] * freq[0]) / (freq[0] * freq[0] - freq[pair] * freq[pair]);
    let c2 = -(freq[pair] * freq[pair]) / (freq[0] * freq[0] - freq[pair] * freq[pair]);
    Some((
        c1 * lcorr[0] + c2 * lcorr[pair],
        c1 * pcorr[0] + c2 * pcorr[pair],
        pair,
    ))
}

// fidelity: udpos_ppp kinematic-no-dynamics + first-epoch init
thread_local! {
    static EPOCH_NO: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static DUMP_DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn udpos(ppp: &mut Ppp, rr0: &[f64; 3]) {
    /* fidelity: udpos_ppp. Fixed mode is constrained to opt.ru with 1E-8
    variance; static mode keeps the estimated position and random-walks only
    its covariance; kinematic mode without dynamics is reinitialized from the
    SPP seed every epoch. The previous implementation always took the final
    branch, causing centimetre-to-decimetre early static transients. */
    if ppp.opt.mode == PMODE_PPP_FIXED {
        for i in 0..3 {
            initx(&mut ppp.x, &mut ppp.p, ppp.opt.ru[i], 1e-8, i);
        }
        return;
    }
    if ppp.x[0] == 0.0 && ppp.x[1] == 0.0 && ppp.x[2] == 0.0 {
        for i in 0..3 {
            initx(&mut ppp.x, &mut ppp.p, rr0[i], VAR_POS, i);
        }
    }
    if ppp.opt.mode == PMODE_PPP_STATIC {
        let nx = ppp.x.len();
        let tt = ppp.tt.abs();
        for i in 0..3 {
            ppp.p[i + i * nx] += ppp.opt.prn[5] * ppp.opt.prn[5] * tt;
        }
        return;
    }
    /* fidelity deviation: upstream dynamics=true uses an NP=9
    position/velocity/acceleration transition. Rust still has the NP=3 layout,
    so the dynamic branch intentionally falls back to the no-dynamics reset;
    this gap is documented in ledger/COVERAGE. */
    for i in 0..3 {
        initx(&mut ppp.x, &mut ppp.p, rr0[i], VAR_POS, i);
    }
}

/// fidelity: udclk_ppp — white noise reset each epoch
fn udclk(ppp: &mut Ppp, dtr: &[f64; NC]) {
    // fidelity: udclk_ppp — EVERY clock state is re-initialized white noise each epoch;
    // the system-i state seeds from dtr[0]+dtr[i] because the SPP inter-system terms
    // hold the receiver inter-system bias (#521: without them the prefit gate rejects
    // every satellite of the system). mrtk-spp yields clocks already in metres.
    for i in 0..NC {
        /* fidelity: upstream sol.dtr stores seconds. udclk_ppp adds those
        second-scale values and then multiplies by CLIGHT; although this API
        receives the solver's metre-scale states, the conversion round trip is
        part of the oracle arithmetic and must not be algebraically flattened. */
        let d0 = dtr[0] / CLIGHT;
        let d = if i == 0 { d0 } else { d0 + dtr[i] / CLIGHT };
        initx(&mut ppp.x, &mut ppp.p, CLIGHT * d, VAR_CLK, ic(i));
    }
}

/// fidelity: udtrop_ppp — init from model, then random-walk process noise
fn udtrop(ppp: &mut Ppp, time: Gtime, rr0: &[f64; 3]) {
    let i = it();
    if ppp.x[i] == 0.0 {
        let pos = ecef2pos(rr0);
        let zazel = [0.0, std::f64::consts::PI / 2.0];
        // fidelity: upstream udtrop_ppp initializes ztd from sbstropcorr (MOPS
        // seasonal met-table model), NOT the saastamoinen tropmodel
        let (ztd, _var) = mrtk_models::atmos::sbstropcorr(time, &pos, &zazel);
        if std::env::var("PPP_PROBE").is_ok() {
            eprintln!(
                "probe ztd-init lat {:.6} lon {:.6} h {:.3} ztd {:.5}",
                pos[0].to_degrees(),
                pos[1].to_degrees(),
                pos[2],
                ztd
            );
        }
        initx(&mut ppp.x, &mut ppp.p, ztd, VAR_ZTD, i);
        if ppp.opt.tropopt == 4 && ppp.x.len() > igrad_e() {
            // fidelity: udtrop_ppp ESTG — north/east gradients initialize as
            // small nonzero states with VAR_GRA. Storage order is the documented
            // Rust tail permutation of upstream IT+1/IT+2.
            initx(&mut ppp.x, &mut ppp.p, 1e-6, VAR_GRA, igrad_n());
            initx(&mut ppp.x, &mut ppp.p, 1e-6, VAR_GRA, igrad_e());
        }
    } else {
        let tt = ppp.tt.abs();
        let nx = ppp.x.len();
        ppp.p[i + i * nx] += ppp.opt.prn[2] * ppp.opt.prn[2] * tt;
        if ppp.opt.tropopt == 4 && ppp.x.len() > igrad_e() {
            let q = (ppp.opt.prn[2] * 0.1) * (ppp.opt.prn[2] * 0.1) * tt;
            for i in [igrad_n(), igrad_e()] {
                ppp.p[i + i * nx] += q;
            }
        }
    }
    let _ = time;
}

/// fidelity: udiono_ppp — per-sat slant iono states initialized from the
/// geometry-free code combination ionp = (P1-P2)/((f1/f1)²-(f1/f2)²);
/// elevation-scaled process noise prn[1]/sin(el) afterwards.
fn udiono(
    ppp: &mut Ppp,
    obs: &[&Obs],
    sats: &[i32],
    _azels: &[[f64; 2]],
    ssr: Option<&[mrtk_nav::has::Ssr]>,
) {
    /* fidelity: upstream first expires old ionosphere states in a separate
    MAXSAT pass, then scans the current observations. This ordering permits an
    expired state to re-initialize in the same epoch; upstream clears only the
    value here, with initx restoring the variance when measurements are valid. */
    for sat in 1..=MAXSAT as i32 {
        let idx = ii(sat);
        if ppp.x[idx] != 0.0 && ppp.ssat[(sat - 1) as usize].outc[0] > 120 {
            ppp.x[idx] = 0.0;
        }
    }
    for (k, &sat) in sats.iter().enumerate() {
        let i = ii(sat);
        let o = obs[k];
        /* fidelity: corr_meas calls in udiono/udbias consume the ssat azel
        memory, not geometry recomputed inside the temporal update. */
        let elmem = ppp.ssat[(sat - 1) as usize].azel_el;
        // per-system slot frequencies — the iono-free denominator is the system's own
        // pair ratio (reduces to FREQ1/FREQ2 for GPS)
        let sys = mrtk_nav::satpos::satsys(sat).0;
        let f0 = freq_of_obs(ppp, sys, sat, o, 0);
        let f1 = freq_of_obs(ppp, sys, sat, o, 1);
        if f0 == 0.0 || f1 == 0.0 {
            if std::env::var("PPP_PROBE").is_ok() {
                eprintln!(
                    "probe sat{} udiono skip: freq zero f0={} f1={}",
                    sat, f0, f1
                );
            }
            continue;
        }
        // fidelity: udiono_ppp denominator — SQR(FREQ1/f0)-SQR(FREQ1/f1): the slant
        // iono state is ALWAYS in GPS-L1-equivalent metres, even for other systems
        let denom = (FREQ1 / f0) * (FREQ1 / f0) - (FREQ1 / f1) * (FREQ1 / f1);
        if ppp.x[i] == 0.0 {
            if o.p[0] == 0.0 || o.p[1] == 0.0 {
                if std::env::var("PPP_PROBE").is_ok() {
                    eprintln!(
                        "probe sat{} udiono skip: p empty {:.1}/{:.1}",
                        sat, o.p[0], o.p[1]
                    );
                }
                continue;
            }
            // fidelity: udiono_ppp — initialization uses corr_meas CORRECTED pseudoranges
            // WHEN OSB is loaded (upstream corr_meas applies scb inside). the no-OSB float
            // reference (ppp_ref.pos) matches raw ONLY because its upstream run had no bia
            // input — osb_corr is zero when tables are empty, so both lanes are correct
            // through the same code path. DO NOT remove the correction (lane-mixup trap,
            // ledger 2026-12-19 session-2 entry supersedes the wrong inversion).
            let Some(p0) = corrected_measurement(ppp, o, 0, elmem, f0, false, 0.0, 0.0, ssr) else {
                continue;
            };
            let Some(p1) = corrected_measurement(ppp, o, 1, elmem, f1, false, 0.0, 0.0, ssr) else {
                continue;
            };
            let ionp = (p0 - p1) / denom;
            initx(&mut ppp.x, &mut ppp.p, ionp, VAR_ION, i);
            let slipf = ppp.ssat[(sat - 1) as usize].slip;
            let slip = slipf[0] & 1 != 0 || slipf[1] & 1 != 0;
            if o.l[0] == 0.0 || o.l[1] == 0.0 || slip {
                ppp.ssat[(sat - 1) as usize].ionc = 0.0;
            } else {
                // fidelity: ssat.ionc — phase-derived iono in metres, negative sign per
                // upstream; corrected phases per corr_meas
                let l0 = corrected_measurement(ppp, o, 0, elmem, f0, true, 0.0, 0.0, ssr);
                let l1 = corrected_measurement(ppp, o, 1, elmem, f1, true, 0.0, 0.0, ssr);
                ppp.ssat[(sat - 1) as usize].ionc = if let (Some(l0), Some(l1)) = (l0, l1) {
                    -(l0 - l1) / denom
                } else {
                    0.0
                };
            }
        } else {
            // fidelity: udiono_ppp — elevation-scaled process noise + phase steering:
            // the slant iono state is stepped by the change in carrier-derived iono (mm-precision
            // phase evolution) so the state tracks ionospheric drift between measurement updates
            // fidelity: udiono_ppp — process noise uses the ssat azel elevation
            // memory visible at entry to udstate, clamped before sin: sin(max(el,5deg))
            let elmem = ppp.ssat[(sat - 1) as usize].azel_el;
            // fidelity: upstream uses ssat.azel even when it is zero; the
            // residual geometry is not a substitute in the temporal update.
            let sinel = elmem.max(5.0f64.to_radians()).sin();
            let nx = ppp.x.len();
            ppp.p[i + i * nx] += (ppp.opt.prn[1] / sinel) * (ppp.opt.prn[1] / sinel) * ppp.tt.abs();
            // fidelity experiment NEGATIVE (ledger): upstream gates steering on slip flags,
            // but my detector chain is not yet bit-exact, so gating skips steering too often
            // (regression 0.021->0.032). disabled until the detector chain matches upstream;
            // missing-phase still skips per upstream.
            // fidelity experiment NEGATIVE x2 (ledger): upstream gates steering on slip
            // flags, but enabling the gate regresses end-to-end parity (0.021->0.032 both
            // times, before and after detection was proven bit-exact). since detection
            // inputs and events are bit-exact yet the gate hurts, the steering chain must
            // differ from upstream in some subtler way; gate stays OFF (PPP_SLIPGATE=1 to
            // enable experimentally) until the mechanism is understood.
            // fidelity: with udbias-first ordering, the slip flags visible here ARE this
            // epoch's detection — the gate is upstream-exact now (PPP_NOSLIPGATE to disable)
            let slipf = ppp.ssat[(sat - 1) as usize].slip;
            let slippage = (slipf[0] & 1 != 0 || slipf[1] & 1 != 0)
                && std::env::var("PPP_NOSLIPGATE").is_err();
            if o.l[0] == 0.0 || o.l[1] == 0.0 || slippage {
                ppp.ssat[(sat - 1) as usize].ionc = 0.0;
                continue;
            }
            let l0c = corrected_measurement(ppp, o, 0, elmem, f0, true, 0.0, 0.0, ssr);
            let l1c = corrected_measurement(ppp, o, 1, elmem, f1, true, 0.0, 0.0, ssr);
            let Some(l0c) = l0c else {
                ppp.ssat[(sat - 1) as usize].ionc = 0.0;
                continue;
            };
            let Some(l1c) = l1c else {
                ppp.ssat[(sat - 1) as usize].ionc = 0.0;
                continue;
            };
            let ionc = -(l0c - l1c) / denom;
            let prev = ppp.ssat[(sat - 1) as usize].ionc;
            if prev != 0.0 && std::env::var("PPP_NOSTEER").is_err() {
                ppp.x[i] += ionc - prev;
            }
            ppp.ssat[(sat - 1) as usize].ionc = ionc;
        }
    }
}

/// geometry-free slip primitive. fidelity: mrtk_ppp.c ppp_gfslip (#802) —
/// at intervals longer than 30.5 s a steady rate learned over the previous
/// long interval is removed before applying the fixed threshold; backward
/// passes use signed negative intervals exactly like upstream.
pub const GF_RATE_MINDT: f64 = 30.5;
pub fn ppp_gfslip(ssat: &mut PppSsat, f: usize, time: Gtime, g1: f64, thres: f64) -> bool {
    let g0 = ssat.gf[f];
    let dg = g1 - g0;
    let rate = ssat.gfr[f];
    let dt = if g0 != 0.0 {
        time.timediff(&ssat.gft[f])
    } else {
        0.0
    };
    ssat.gf[f] = g1;
    ssat.gft[f] = time;
    ssat.gfr[f] = if dt.abs() > GF_RATE_MINDT {
        dg / dt
    } else {
        0.0
    };
    if g0 == 0.0 || dg.abs() <= thres {
        return false;
    }
    dt.abs() <= GF_RATE_MINDT || (dg - rate * dt).abs() > thres
}

/// fidelity: detslp_ssr — phase-bias discontinuity indicator per observation frequency.
/// MADOCA uses the direct mcssr bias-code mapping; HAS uses its valid-bias fallback chain.
fn detslp_ssr(ppp: &mut Ppp, obs: &[&Obs], sats: &[i32], ssr: Option<&[mrtk_nav::has::Ssr]>) {
    if !(ppp.opt.sateph == 3 || ppp.opt.sateph == 4) {
        return;
    }
    let Some(table) = ssr else {
        return;
    };
    for (k, &sat) in sats.iter().enumerate() {
        if sat < 1 || sat as usize > MAXSAT {
            continue;
        }
        let Some(rec) = table.get((sat - 1) as usize) else {
            continue;
        };
        if rec.t0[5].sec == 0 {
            continue;
        }
        let sys = mrtk_nav::satpos::satsys(sat).0;
        let sysbits = match sys {
            mrtk_nav::satpos::NavSys::Gps => mrtk_nav::has::SYS_GPS,
            mrtk_nav::satpos::NavSys::Gal => mrtk_nav::has::SYS_GAL,
            _ => 0,
        };
        for f in 0..NFREQ {
            let code = crate::ssr_meas::packed_obs_code(obs[k].code[f]);
            if code == 0 {
                continue;
            }
            let ssrcode = if ppp.opt.correction == crate::ssr_meas::CORR_GAL_HAS {
                mrtk_nav::has::has_sel_bias(rec, sysbits, code, true)
            } else {
                mrtk_nav::mcssr::mcssr_sel_biascode(sys, code)
            };
            if ssrcode == 0 || rec.pbias[(ssrcode - 1) as usize] == 0.0 {
                continue;
            }
            let si = (sat - 1) as usize;
            let discont0 = ppp.ssat[si].discont[f];
            let discont1 = rec.discnt[(ssrcode - 1) as usize];
            ppp.ssat[si].discont[f] = discont1;
            if discont0 != discont1 {
                ppp.ssat[si].slip[f] |= 1;
            }
        }
    }
}

/// fidelity: udbias_ppp bias initialization arithmetic. `freq1/freq2/freq3`
/// are the actual first/second/current observation frequencies; preserving this
/// unscaled ratio form is required because the algebraically equivalent
/// GPS-L1-scaled form rounds differently.
fn udbias_value(p0: f64, p1: f64, lf: f64, pf: f64, freq1: f64, freq2: f64, freq3: f64) -> f64 {
    let r12 = freq1 / freq2;
    let ion = (p0 - p1) / (1.0 - r12 * r12);
    let r13 = freq1 / freq3;
    let sq13 = r13 * r13;
    lf - pf + (2.0 * ion) * sq13
}

/// tolerance of epoch time difference — fidelity: upstream DTTOL built
/// without OBS_100HZ (0.025 s)
const DTTOL: f64 = 0.025;

/// fidelity: mrtk_ppp.c detslp_dop (demo5) — cycle-slip detection by comparing
/// the phase rate between epochs with the measured Doppler. Rust realtime
/// receivers already store observations in semantic frequency slots, so the
/// upstream sigplan slot resolution is the identity here.
fn detslp_dop(ppp: &mut Ppp, obs: &[&Obs]) {
    if ppp.opt.thresdop <= 0.0 {
        return;
    }
    let nf = NFREQ;
    let mut dopdif = vec![[0.0f64; NFREQ]; obs.len()];
    // fidelity: the reference mean is accumulated inside the detection loop
    // itself, so only rows that survived the data/memory/time guards can
    // contribute; rows already beyond 3x threshold are excluded
    let mut mean_dop = 0.0;
    let mut ndop = 0usize;
    for (i, o) in obs.iter().enumerate() {
        let sat = o.sat;
        if sat < 1 || (sat - 1) as usize >= ppp.ssat.len() {
            continue;
        }
        let si = (sat - 1) as usize;
        for f in 0..nf {
            if o.l[f] == 0.0 || o.d[f] == 0.0 || ppp.ssat[si].ph[f] == 0.0 {
                continue;
            }
            let tt = o.time.timediff(&ppp.ssat[si].pt[f]);
            if tt.abs() < DTTOL {
                continue;
            }
            // fidelity: upstream dph is the phase advance rate in cycle/s and
            // dpt negates the RINEX Doppler sign convention
            let dph = (o.l[f] - ppp.ssat[si].ph[f]) / tt;
            let dpt = -o.d[f];
            dopdif[i][f] = dph - dpt;
            if dopdif[i][f].abs() < 3.0 * ppp.opt.thresdop {
                mean_dop += dopdif[i][f];
                ndop += 1;
            }
        }
    }
    if ndop == 0 {
        return;
    }
    mean_dop /= ndop as f64;
    for (i, o) in obs.iter().enumerate() {
        let sat = o.sat;
        if sat < 1 || (sat - 1) as usize >= ppp.ssat.len() {
            continue;
        }
        let si = (sat - 1) as usize;
        for f in 0..nf {
            if dopdif[i][f] == 0.0 {
                continue;
            }
            if (dopdif[i][f] - mean_dop).abs() > ppp.opt.thresdop {
                ppp.ssat[si].slip[f] |= 1;
            }
        }
    }
}

/// fidelity: udbias_ppp core — process noise + init bias as L-P difference.
/// The current implementation keeps per-frequency non-IFLC bias states.
fn udbias(ppp: &mut Ppp, obs: &[&Obs], sats: &[i32], ssr: Option<&[mrtk_nav::has::Ssr]>) {
    let tt = ppp.tt.abs();
    // fidelity: udbias_ppp — the outage counter increments for EVERY satellite each epoch
    // (not just observed ones); it resets only when the satellite was actually used in the
    // filter (vsat). a dropped/unused satellite's bias expires after maxout epochs.
    for ssi in ppp.ssat.iter_mut() {
        for f in 0..NFREQ {
            // fidelity: udbias_ppp — slip flags are per-epoch: cleared before detection
            // runs, so a flag set this epoch is visible to next epoch's udiono exactly once
            ssi.slip[f] = 0;
        }
    }
    detslp_ssr(ppp, obs, sats, ssr);
    // fidelity: upstream udbias order — detslp_dop runs after detslp_ssr and
    // before the per-observation code/gf/mw detection scan
    detslp_dop(ppp, obs);
    /* fidelity: upstream expiry is a separate per-frequency MAXSAT pass before
    observations are scanned. Missing satellites therefore age out without
    waiting for their next appearance. */
    for f in 0..NFREQ {
        for sat in 1..=MAXSAT as i32 {
            let si = (sat - 1) as usize;
            ppp.ssat[si].outc[f] = ppp.ssat[si].outc[f].saturating_add(1);
            if ppp.ssat[si].outc[f] > ppp.opt.maxout {
                initx(&mut ppp.x, &mut ppp.p, 0.0, 0.0, ib(sat, f));
            }
        }
    }
    for (k, &sat) in sats.iter().enumerate() {
        let o = obs[k];
        /* fidelity: corr_meas in udbias consumes ssat.azel memory. */
        let elmem = ppp.ssat[(sat - 1) as usize].azel_el;
        let sys = mrtk_nav::satpos::satsys(sat).0;
        let f0 = freq_of_obs(ppp, sys, sat, o, 0);
        let f1 = freq_of_obs(ppp, sys, sat, o, 1);
        // fidelity: detslp_code — a resolved observation-code change marks a
        // slip after the first nonzero code has been recorded
        for f in 0..NFREQ {
            let code = crate::ssr_meas::packed_obs_code(o.code[f]);
            let prev = ppp.ssat[(sat - 1) as usize].codeprev[f];
            if code != prev {
                ppp.ssat[(sat - 1) as usize].codeprev[f] = code;
                if prev != 0 {
                    ppp.ssat[(sat - 1) as usize].slip[f] |= 1;
                }
            }
        }
        // fidelity: detslp_gf — geometry-free phase jump detection (thresslip=0.05m default);
        // a jump marks slip on both frequencies, resetting the biases below
        let mut gf_slip = false;
        if o.l[0] != 0.0 && o.l[1] != 0.0 && f0 != 0.0 && f1 != 0.0 {
            // fidelity: upstream gfmeas differences carrier cycles first, then scales
            // the cycle difference to metres.
            let g1 = (o.l[0] / f0 - o.l[1] / f1) * CLIGHT;
            let g0 = ppp.ssat[(sat - 1) as usize].gf[1];
            if ppp.opt.thresslip != 0.0 {
                gf_slip = ppp_gfslip(
                    &mut ppp.ssat[(sat - 1) as usize],
                    1,
                    o.time,
                    g1,
                    ppp.opt.thresslip,
                );
            }
            if gf_slip {
                mrtk_core::trace::trace(
                    None,
                    2,
                    &format!(
                        "detslip_gf: slip detected {} sat={:2} f=2 gf={:8.3}->{:8.3}\n",
                        satid_str(sat),
                        sat,
                        g0,
                        g1
                    ),
                );
                ppp.ssat[(sat - 1) as usize].slip[0] |= 1;
                ppp.ssat[(sat - 1) as usize].slip[1] |= 1;
            }
            // fidelity: detslp_mw — Melbourne-Wubbena jump, THRES_MW_JUMP=10 (m);
            // wide-lane combination catches slips GF smoothing can hide
            if o.p[0] != 0.0 && o.p[1] != 0.0 {
                let w1 = (o.l[0] - o.l[1]) * CLIGHT / (f0 - f1)
                    - (f0 * o.p[0] + f1 * o.p[1]) / (f0 + f1);
                let w0 = ppp.ssat[(sat - 1) as usize].mw;
                ppp.ssat[(sat - 1) as usize].mw = w1;
                if w0 != 0.0 && (w1 - w0).abs() > 10.0 {
                    // fidelity: detslp_mw marks both ends of the frequency pair;
                    // treating it as a GF-only flag loses pseudorange-driven jumps
                    ppp.ssat[(sat - 1) as usize].slip[0] |= 1;
                    ppp.ssat[(sat - 1) as usize].slip[1] |= 1;
                    if std::env::var("PPP_DEBUG").is_ok() {
                        eprintln!("MW slip sat{}", sat);
                    }
                }
            }
        }
        for f in 0..NFREQ {
            if ppp.opt.ionoopt == IONOOPT_IFLC && f > 0 {
                continue;
            }
            let j = ib(sat, f);
            // fidelity: upstream adds phase-bias process noise for every scanned
            // observation row before deciding whether initialization is possible
            let nx = ppp.x.len();
            ppp.p[j + j * nx] += ppp.opt.prn[0] * ppp.opt.prn[0] * tt;
            // slip detection — LLI flag, GF/MW jump, SSR discontinuity
            if std::env::var("PPP_LLIDBG").is_ok() && (o.lli[f] & 1 != 0 || gf_slip) {
                eprintln!(
                    "slipreset sat{} f{} lli={} gf={}",
                    sat, f, o.lli[f], gf_slip
                );
            }
            if o.l[f] != 0.0 && o.lli[f] & 3 != 0 {
                ppp.ssat[(sat - 1) as usize].slip[f] = 1;
            }
            let slipped = if ppp.opt.ionoopt == IONOOPT_IFLC {
                (ppp.ssat[(sat - 1) as usize].slip[0] | ppp.ssat[(sat - 1) as usize].slip[1]) & 1
                    != 0
            } else {
                ppp.ssat[(sat - 1) as usize].slip[f] & 1 != 0
            };

            // fidelity: udbias_ppp — bias = L - P + 2*ion*(freq1/freq3)^2.
            // L/P use corr_meas corrected observations, while the iono term
            // deliberately uses RAW pseudoranges upstream. A slip alone does not
            // clear the prior state: upstream rewrites it only when a usable
            // corrected bias exists in the same epoch.
            let mut bias = None;
            if ppp.opt.ionoopt == IONOOPT_IFLC {
                let zero_ant = [0.0; NOBSSLOT];
                if let Some((lc, pc, _pair)) = iflc_corrected_pair(
                    ppp,
                    mrtk_nav::satpos::satsys(sat).0,
                    sat,
                    o,
                    elmem,
                    &zero_ant,
                    ssr,
                    0.0,
                ) {
                    bias = Some(lc - pc);
                }
            } else if o.l[f] != 0.0 && o.p[f] != 0.0 && o.p[0] != 0.0 && o.p[1] != 0.0 {
                let freq = if f == 0 { f0 } else { f1 };
                if let (Some(pf), Some(lf)) = (
                    corrected_measurement(ppp, o, f, elmem, freq, false, 0.0, 0.0, ssr),
                    corrected_measurement(ppp, o, f, elmem, freq, true, 0.0, 0.0, ssr),
                ) {
                    let value = udbias_value(o.p[0], o.p[1], lf, pf, f0, f1, freq);
                    if std::env::var("PPP_PROBE").is_ok() {
                        let r12 = f0 / f1;
                        let ion_dbg = (o.p[0] - o.p[1]) / (1.0 - r12 * r12);
                        eprintln!(
                            "probe bias-init ep{} sat{} f{} lf={:.3} pf={:.3} ion={:.4} bias={:.4}",
                            EPOCH_NO.with(|e| e.get()),
                            sat,
                            f,
                            lf,
                            pf,
                            ion_dbg,
                            value
                        );
                    }
                    bias = Some(value);
                }
            }
            if let Some(value) = bias {
                if value != 0.0 && (ppp.x[j] == 0.0 || slipped) {
                    initx(&mut ppp.x, &mut ppp.p, value, VAR_BIAS, j);
                }
            }
        }
    }
}

/// yaw_nominal/yaw_angle. fidelity: mrtk_ppp.c — nominal yaw model
fn yaw_nominal(beta: f64, mu: f64) -> f64 {
    if beta.abs() < 1e-12 && mu.abs() < 1e-12 {
        return std::f64::consts::PI;
    }
    (-beta.tan()).atan2(mu.sin()) + std::f64::consts::PI
}

fn normv3(v: [f64; 3]) -> Option<[f64; 3]> {
    // fidelity: upstream normv3 delegates to norm(), whose dot accumulation is backwards.
    let n = norm3(v);
    if n < 1e-12 {
        None
    } else {
        Some([v[0] / n, v[1] / n, v[2] / n])
    }
}
fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    // fidelity: upstream dot() accumulates from the last element backwards.
    a[2] * b[2] + a[1] * b[1] + a[0] * b[0]
}
fn norm3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

/// satellite yaw attitude. fidelity: sat_yaw mrtk_ppp.c — sun-position based
/// nominal yaw steering; rs6 is satellite position+velocity (ECEF)
fn sat_yaw(time: Gtime, rs6: &[f64; 6]) -> Option<([f64; 3], [f64; 3])> {
    use mrtk_core::coord::OMGE;
    // fidelity: sat_yaw uses sunmoonpos() — the ECEF sun position in the same
    // frame as the satellite orbit/velocity vectors. Using the intermediate
    // ECI vector rotates the yaw frame and shifts phase windup by large
    // fractional-cycle errors.
    let (rsun, _rmoon, _) = mrtk_models::astro::sunmoonpos(time_gpst2utc(time), &[0.0; 3]);
    let rs = [rs6[0], rs6[1], rs6[2]];
    let mut ri = *rs6;
    ri[3] -= OMGE * ri[1];
    ri[4] += OMGE * ri[0];
    let n = cross3([ri[0], ri[1], ri[2]], [ri[3], ri[4], ri[5]]);
    let p = cross3(rsun, n);
    let es = normv3(rs)?;
    let esun = normv3(rsun)?;
    let en = normv3(n)?;
    let ep = normv3(p)?;
    let beta = std::f64::consts::PI / 2.0 - dot3(esun, en).acos();
    let e = dot3(es, ep).acos();
    let mut mu = std::f64::consts::PI / 2.0 + if dot3(es, esun) <= 0.0 { -e } else { e };
    if mu < -std::f64::consts::PI / 2.0 {
        mu += 2.0 * std::f64::consts::PI;
    } else if mu >= std::f64::consts::PI / 2.0 {
        mu -= 2.0 * std::f64::consts::PI;
    }
    let yaw = yaw_nominal(beta, mu);
    let ex = cross3(en, es);
    let (cosy, siny) = (yaw.cos(), yaw.sin());
    let mut exs = [0.0; 3];
    let mut eys = [0.0; 3];
    for i in 0..3 {
        exs[i] = -siny * en[i] + cosy * ex[i];
        eys[i] = -cosy * en[i] - siny * ex[i];
    }
    Some((exs, eys))
}

/// phase windup in cycles. fidelity: model_phw mrtk_ppp.c — full geometry with
/// satellite yaw attitude and receiver antenna enu frame; phw continuity in cycles
/// debug-only short hms formatter for env-gated comparison dumps
pub fn fmt_time_short(t: mrtk_core::time::Gtime) -> String {
    let (_week, tow) = t.time2gpst();
    let h = (tow / 3600.0) as u32 % 24;
    let m = (tow / 60.0) as u32 % 60;
    let s = tow % 60.0;
    format!("{:02}:{:02}:{:05.2}", h, m, s)
}

pub fn phase_windup(time: Gtime, rs6: &[f64; 6], rr: &[f64; 3], phw: &mut f64) -> f64 {
    let Some((exs, eys)) = sat_yaw(time, rs6) else {
        return *phw;
    };
    let r = [rr[0] - rs6[0], rr[1] - rs6[1], rr[2] - rs6[2]];
    let Some(ek) = normv3(r) else {
        return *phw;
    };
    // receiver antenna unit vectors: x = north, y = west — fidelity: xyz2enu row order
    let pos = ecef2pos(rr);
    let (sinlat, coslat) = (pos[0].sin(), pos[0].cos());
    let (sinlon, coslon) = (pos[1].sin(), pos[1].cos());
    // enu matrix rows: E[0..2]=east, E[3..5]=north, E[6..8]=up in upstream layout;
    // upstream x=north = row1, y=west = -row0
    let north = [-sinlat * coslon, -sinlat * sinlon, coslat];
    let east = [-sinlon, coslon, 0.0];
    let exr = north;
    let eyr = [-east[0], -east[1], -east[2]];
    let eks = cross3(ek, eys);
    let ekr = cross3(ek, eyr);
    let mut ds = [0.0; 3];
    let mut dr = [0.0; 3];
    for i in 0..3 {
        ds[i] = exs[i] - ek[i] * dot3(ek, exs) - eks[i];
        dr[i] = exr[i] - ek[i] * dot3(ek, exr) + ekr[i];
    }
    let mut cosp = dot3(ds, dr) / norm3(ds) / norm3(dr);
    cosp = cosp.clamp(-1.0, 1.0);
    let mut ph = cosp.acos() / (2.0 * std::f64::consts::PI);
    let drs = cross3(ds, dr);
    if dot3(ek, drs) < 0.0 {
        ph = -ph;
    }
    *phw = ph + (*phw - ph + 0.5).floor();
    *phw
}

/// gpst→utc for sunmoonpos. fidelity: gpst2utc
pub fn time_gpst2utc(t: Gtime) -> Gtime {
    t.gpst2utc()
}

/// fidelity: testeclipse — exclude measurements of eclipsing satellites. without
/// antenna type information (no atx) every satellite is a candidate (upstream
/// `*type` empty-guard semantics); sun-earth-satellite angle inside the earth
/// shadow cone zeroes the position rows, which the residual formation drops
/// via the r0<=0 gate
fn testeclipse(
    time: Gtime,
    rs: &mut [[f64; 3]],
    obs: &[&Obs],
    satpcv: &[Option<mrtk_models::antenna::Pcv>],
) {
    let (rsun, _, _) = mrtk_models::astro::sunmoonpos(time.gpst2utc(), &[0.0; 3]);
    let nrm = (rsun[0] * rsun[0] + rsun[1] * rsun[1] + rsun[2] * rsun[2]).sqrt();
    if nrm <= 0.0 {
        return;
    }
    let esun = [rsun[0] / nrm, rsun[1] / nrm, rsun[2] / nrm];
    for (row, o) in rs.iter_mut().zip(obs.iter()) {
        /* fidelity: upstream testeclipse only applies the geometric exclusion
        to satellites whose antenna type is BLOCK IIA; an empty type is the
        permissive legacy case. */
        let atype = satpcv
            .get((o.sat - 1) as usize)
            .and_then(|p| p.as_ref())
            .map(|p| p.atype.as_str())
            .unwrap_or("");
        if !atype.is_empty() && !atype.contains("BLOCK IIA") {
            continue;
        }
        let r = (row[0] * row[0] + row[1] * row[1] + row[2] * row[2]).sqrt();
        if r <= 0.0 {
            continue;
        }
        let mut cosa = (row[0] * esun[0] + row[1] * esun[1] + row[2] * esun[2]) / r;
        cosa = cosa.clamp(-1.0, 1.0);
        let ang = cosa.acos();
        if ang < std::f64::consts::PI / 2.0 || r * ang.sin() > mrtk_core::coord::RE_WGS84 {
            continue;
        }
        row[0] = 0.0;
        row[1] = 0.0;
        row[2] = 0.0;
    }
}

fn snratio(snr: f64) -> u16 {
    // fidelity: src/data/mrtk_rinex.c snr_val — SNR_UNIT=0.001 quantization
    if snr <= 0.0 {
        0
    } else {
        (snr / 0.001 + 0.5) as u16
    }
}

/// fidelity: the shared-ssat bookkeeping portion of upstream update_stat.
/// Solution fields, receiver clocks and AR covariance are owned by pppos/rtksvr
/// in Rust; this helper owns lock/outage, raw SNR and cumulative slip status.
fn update_ssat_status(ppp: &mut Ppp, obs: &[&Obs]) {
    for o in obs {
        let si = (o.sat - 1) as usize;
        if si >= ppp.ssat.len() {
            continue;
        }
        for f in 0..NFREQ {
            if ppp.ssat[si].vsat[f] != 0 {
                ppp.ssat[si].lock[f] += 1;
                ppp.ssat[si].outc[f] = 0;
            }
            // fidelity: update_stat copies every input row's SNR independent of
            // residual acceptance. Rust realtime receivers already store observations
            // in semantic sigplan slots before conversion to this RINEX-facing row.
            ppp.ssat[si].snr[f] = snratio(o.snr[f]);
            // fidelity: update_stat refreshes the previous phase/time memory used
            // by detslp_dop only for nonzero phase rows
            if o.l[f] != 0.0 {
                ppp.ssat[si].pt[f] = o.time;
                ppp.ssat[si].ph[f] = o.l[f];
            }
        }
    }
    for ssat in &mut ppp.ssat {
        for f in 0..NFREQ {
            if ssat.slip[f] & 3 != 0 {
                ssat.slipc[f] += 1;
            }
        }
    }
}

/// per-epoch PPP processing. fidelity: pppos chain (MAX_ITER iterations, prefit/postfit)
/// returns position or None
pub fn ppp_epoch(
    ppp: &mut Ppp,
    time: Gtime,
    obs: &[&Obs],
    rs: &[[f64; 3]],
    vel: &[[f64; 3]],
    dts: &[f64],
    var_rs: &[f64],
    rr0: &[f64; 3],
    dtr: &[f64; NC],
    iono_corr: Option<&mrtk_nav::pppiono::PppIonoCorr>,
    ssr: Option<&[mrtk_nav::has::Ssr]>,
) -> Option<([f64; 3], u8)> {
    let n = obs.len();
    // fidelity: estpos writes sol.time=timeadd(obs[0].time,-x[3]/CLIGHT);
    // rtkpos then sets rtk->tt from that clock-adjusted solution time before
    // pppos, including epochs whose PPP update later fails. Computing it here
    // (rather than after convergence) makes process noise active from the
    // second epoch instead of delayed by one epoch.
    let sol_time = time.timeadd(-dtr[0] / CLIGHT);
    ppp.sol_time = sol_time;
    ppp.tt = match ppp.prev_time {
        Some(pt) => sol_time.timediff(&pt),
        None => 0.0,
    };
    ppp.prev_time = Some(sol_time);
    if n < 4 {
        return None;
    }
    // fidelity: testeclipse in ppppos runs only when posopt[3] is enabled;
    // PPP_NO_ECLIPSE remains a diagnostic ablation of that configured path.
    let mut rs_owned;
    let rs = if ppp.opt.exclude_eclipse && std::env::var("PPP_NO_ECLIPSE").is_err() {
        rs_owned = rs.to_vec();
        testeclipse(time, &mut rs_owned, obs, &ppp.satpcv);
        &rs_owned[..]
    } else {
        rs
    };
    EPOCH_NO.with(|e| e.set(e.get() + 1));
    let _rows_probe = std::env::var("PPP_ROWS").is_ok();
    let sats: Vec<i32> = obs.iter().map(|o| o.sat).collect();
    // temporal updates
    udpos(ppp, rr0);
    udclk(ppp, dtr);
    // fidelity: udtrop_ppp evaluates the seasonal SBAS met model at the
    // clock-adjusted rtk->sol.time, not the raw observation epoch.
    udtrop(ppp, sol_time, rr0);
    let pos0 = ecef2pos(rr0);
    let azels: Vec<[f64; 2]> = rs
        .iter()
        .map(|r| {
            let mut e = [r[0] - rr0[0], r[1] - rr0[1], r[2] - rr0[2]];
            // fidelity: satazel expects a unit line-of-sight vector; unnormalized input
            // makes asin(enu[2]) NaN, silently breaking elevation-dependent logic
            let nrm = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
            if nrm > 0.0 {
                e[0] /= nrm;
                e[1] /= nrm;
                e[2] /= nrm;
            }
            mrtk_core::coord::satazel(&pos0, &e).1
        })
        .collect();
    // fidelity: upstream udstate order is udbias BEFORE udiono — detection sets the
    // slip flags in udbias, and udiono's steering reads them in the SAME epoch, so a
    // cycle-slip jump never contaminates the iono state. (ordering inversion was the
    // root cause of the ep52+ iono divergence; ledger session 16-17)
    udbias(ppp, obs, &sats, ssr);
    if ppp.opt.ionoopt == IONOOPT_EST {
        udiono(ppp, obs, &sats, &azels, ssr);
    }
    // fidelity: pppos computes the tidal receiver displacement once from the
    // temporal pre-epoch state and passes that fixed dr into every residual pass;
    // it is not recomputed from the post-filter position.
    let tide_dr = if (ppp.opt.tidecorr || std::env::var("PPP_TIDES").is_ok()) && !obs.is_empty() {
        let rr_state = [ppp.x[0], ppp.x[1], ppp.x[2]];
        let tideopt = if ppp.opt.tidecorr_mode == 1 { 1 } else { 7 };
        if let Some(erp) = &ppp.erp {
            mrtk_models::tides::tidedisp_erp(time.gpst2utc(), &rr_state, tideopt, Some(erp), None)
        } else {
            /* upstream still passes the non-null nav->erp object when no ERP
            file was read, so the mean-pole-only zero-erpv lane applies */
            mrtk_models::tides::tidedisp(time.gpst2utc(), &rr_state, tideopt, &[0.0; 3], None)
        }
    } else {
        [0.0; 3]
    };
    // fidelity: upstream pppos iteration — each iteration restarts from the pre-epoch state
    // copy and applies ONE filter update; the loop only repeats when postfit residual rejection
    // excludes another satellite (worst-first, one per iteration). It is an outlier-exclusion
    // loop, not a nonlinear relinearization loop.
    let mut xp = ppp.x.clone();
    let mut pp = ppp.p.clone();
    let nx = xp.len();
    let mut exc = vec![false; n];
    let mut ok = false;
    for _iter in 0..MAX_ITER {
        xp.copy_from_slice(&ppp.x);
        pp.copy_from_slice(&ppp.p);
        let (nv, v, h, r, _pos_ecef) = ppp_res(
            ppp, true, obs, rs, vel, dts, var_rs, &xp, &tide_dr, &mut exc, iono_corr, ssr,
        );
        if std::env::var("PPP_DEBUG").is_ok() {
            let vmax = v.iter().cloned().fold(0.0f64, |a, b| a.max(b.abs()));
            eprintln!("ppp iter nv={} vmax={:.2} x0={:.2}", nv, vmax, xp[0]);
        }
        if nv == 0 {
            if std::env::var("PPP_FAIL").is_ok() {
                eprintln!("fail: nv=0 at iter");
            }
            return None;
        }
        if std::env::var("PPP_DUMP_FILTER").is_ok()
            && EPOCH_NO.with(|e| e.get())
                == std::env::var("PPP_DUMP_AT")
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
            && _iter == 0
            && !DUMP_DONE.with(|d| d.replace(true))
        {
            use std::io::Write;
            let mut f = std::fs::File::create("/tmp/fdump.txt").unwrap();
            writeln!(f, "nx {} nv {}", nx, nv).unwrap();
            writeln!(
                f,
                "x {}",
                xp.iter()
                    .map(|v| format!("{:.10e}", v))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
            .unwrap();
            writeln!(
                f,
                "v {}",
                v.iter()
                    .map(|v| format!("{:.10e}", v))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
            .unwrap();
            for row in 0..nv {
                writeln!(
                    f,
                    "h {}",
                    (0..nx)
                        .map(|c| format!("{:.6e}", h[c + row * nx]))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
                .unwrap();
            }
            for row in 0..nv {
                writeln!(
                    f,
                    "r {}",
                    (0..nv)
                        .map(|c| format!("{:.6e}", r[c + row * nv]))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
                .unwrap();
            }
            for row in 0..nx {
                writeln!(
                    f,
                    "p {}",
                    (0..nx)
                        .map(|c| format!("{:.6e}", pp[c + row * nx]))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
                .unwrap();
            }
            eprintln!("filter matrices dumped");
        }
        if !filter_update(&mut xp, &mut pp, &h, &v, &r, nv) {
            if std::env::var("PPP_FAIL").is_ok() {
                eprintln!("fail: filter");
            }
            return None;
        }
        // diagnostic: extra re-linearized updates within the epoch (PPP_MULTI=count)
        if let Ok(mc) = std::env::var("PPP_MULTI") {
            for _ in 0..mc.parse::<usize>().unwrap_or(0) {
                let (nvx, vx, hx, rx, _) = ppp_res(
                    ppp, true, obs, rs, vel, dts, var_rs, &xp, &tide_dr, &mut exc, iono_corr, ssr,
                );
                if nvx == 0 || !filter_update(&mut xp, &mut pp, &hx, &vx, &rx, nvx) {
                    break;
                }
            }
        }
        // postfit residuals — ppp_res excludes the worst outlier satellite and reports failure
        let (nv2, _v2, _h2, _r2, _) = ppp_res(
            ppp, false, obs, rs, vel, dts, var_rs, &xp, &tide_dr, &mut exc, iono_corr, ssr,
        );
        if nv2 > 0 {
            ok = true;
            break;
        }
    }
    if !ok {
        if std::env::var("PPP_FAIL").is_ok() {
            eprintln!("fail: no convergence");
        }
        return None;
    }
    if std::env::var("PPP_ELV").is_ok() {
        for (i, o) in obs.iter().enumerate() {
            if i < exc.len() && !exc[i] {
                eprintln!(
                    "elv ep{} sat{} el {:.1} ex{}",
                    EPOCH_NO.with(|e| e.get()),
                    o.sat,
                    azels[i][1].to_degrees(),
                    exc[i] as u8
                );
            }
        }
    }
    if std::env::var("PPP_ROWS").is_ok() {
        let (_nv, _v, _h, _r, _) = (0, 0, 0, 0, 0);
        let mut used_sats: Vec<i32> = obs
            .iter()
            .filter(|o| {
                let idx = obs
                    .iter()
                    .position(|x| x.sat == o.sat)
                    .unwrap_or(usize::MAX);
                idx < exc.len() && !exc[idx]
            })
            .map(|o| o.sat)
            .collect();
        used_sats.sort();
        used_sats.dedup();
        eprintln!("rows ep{} {:?}", EPOCH_NO.with(|e| e.get()), used_sats);
    }
    // fidelity: upstream commits immediately on first rejection-free pass — no chi-square gate
    ppp.x.copy_from_slice(&xp);
    ppp.p.copy_from_slice(&pp);
    if std::env::var("PPP_PDUMP").is_ok() {
        use std::io::Write;
        let mut fp = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("/tmp/rsstates.txt")
            .unwrap();
        let ep = EPOCH_NO.with(|e| e.get());
        write!(
            fp,
            "ep{} x0 {:.6} x1 {:.6} x2 {:.6} clk {:.4} ztd {:.5} zp {:.6e}",
            ep,
            xp[0],
            xp[1],
            xp[2],
            xp[ic(0)],
            xp[it()],
            pp[it() + it() * nx]
        )
        .unwrap();
        for (k, &sat) in sats.iter().take(12).enumerate() {
            let _ = k;
            write!(
                fp,
                " s{} ion {:.4} ip {:.3e} b1 {:.4} bp {:.3e}",
                sat,
                xp[ii(sat)],
                pp[ii(sat) + ii(sat) * nx],
                xp[ib(sat, 0)],
                pp[ib(sat, 0) + ib(sat, 0) * nx]
            )
            .unwrap();
        }
        writeln!(fp).unwrap();
    }
    if std::env::var("PPP_STD").is_ok() {
        let std3 = (pp[0] + pp[1 + nx] + pp[2 + 2 * nx]).sqrt();
        eprintln!("pppstd pos={:.3}", std3);
    }
    if std::env::var("PPP_STATE").is_ok() {
        let sd = |i: usize| pp[i + i * nx].sqrt();
        eprintln!(
            "state ztd={:.4}({:.2}) ion1={:.4}({:.2}) b1={:.4}({:.2}) posstd={:.2}",
            xp[it()],
            sd(it()),
            xp[ii(1)],
            sd(ii(1)),
            xp[ib(1, 0)],
            sd(ib(1, 0)),
            (pp[0] + pp[1 + nx] + pp[2 + 2 * nx]).sqrt()
        );
    }
    // fidelity: mrtk_ppp.c pppos tail — ambiguity resolution on xp/Pp, validated by a
    // postfit ppp_res pass (iter=9); fixed states land in xa/Pa, quality 6 when NL-fixed
    // fidelity: upstream stat selection — narrow-lane fixed (ppp_ar ret>1)
    // yields SOLQ_FIX(1); WL-only (ret==1, SOLQ_FIX_WL=99) is rebranded
    // SOLQ_PPP(6) at output (mrtk_ppp.c:1985), as is a failed AR.
    let ret = if std::env::var("PPP_NOAR").is_ok() {
        0
    } else {
        crate::ar::ppp_ar(ppp, obs, &exc, &azels, &mut xp, &mut pp)
    };
    let mut quality = 6u8;
    let mut ar_valid = false;
    if ret > 0 {
        let (nv9, _v9, _h9, _r9, _) = ppp_res(
            ppp,
            false,
            obs,
            rs,
            vel,
            dts,
            var_rs,
            &xp,
            &tide_dr,
            &mut exc.clone(),
            iono_corr,
            ssr,
        );
        if nv9 > 0 {
            ppp.xa.copy_from_slice(&xp);
            ppp.pa.copy_from_slice(&pp);
            ar_valid = true;
            /* fidelity: stat=SOLQ_FIX only inside the validated-AR branch —
            narrow-lane fixed (ret>1); WL-only rebrands to SOLQ_PPP at output */
            if ret > 1 {
                quality = 1;
            }
        }
    }
    // fidelity: update_stat runs only after a successful pppos epoch and
    // consumes the final residual pass's vsat bits. Outage counters therefore
    // survive generated-but-rejected or failed-filter rows.
    update_ssat_status(ppp, obs);
    // fidelity: upstream update_stat writes the solution from xp/Pp whenever the AR
    // validation passes — including WL-only fixes (SOLQ_FIX_WL) — not just NL-fixed.
    // restricting xa to NL-fixed here dropped the WL constraint from the output positions.
    let out = if ar_valid {
        ppp.xa.clone()
    } else {
        ppp.x.clone()
    };
    /* fidelity: rtksvr/postproc copy sol.qr into prev_qr after every positioning
    epoch. update_stat writes qr from Pa whenever the validated AR covariance is
    used and otherwise from P; both paths pass through float solution precision. */
    let cov = if ar_valid { &ppp.pa } else { &ppp.p };
    ppp.prev_qr = [
        cov[0] as f32 as f64,
        cov[1 + nx] as f32 as f64,
        cov[2 + 2 * nx] as f32 as f64,
        cov[1] as f32 as f64,
        cov[2 + nx] as f32 as f64,
        cov[2] as f32 as f64,
    ];
    Some(([out[0], out[1], out[2]], quality))
}

// LAPACK FFI — the upstream reference binary links system LAPACK/BLAS; replicating
// the exact operation sequence (dgemm/dgetrf/dgetri) bit-for-bit removes matrix
// numerics as a divergence source. The default build uses it unconditionally.
#[cfg(feature = "lapack-ffi")]
mod lapack_ffi {
    extern "C" {
        fn dgemm_(
            transa: *const u8,
            transb: *const u8,
            m: *const i32,
            n: *const i32,
            k: *const i32,
            alpha: *const f64,
            a: *const f64,
            lda: *const i32,
            b: *const f64,
            ldb: *const i32,
            beta: *const f64,
            c: *mut f64,
            ldc: *const i32,
        );
        fn dgetrf_(
            m: *const i32,
            n: *const i32,
            a: *mut f64,
            lda: *const i32,
            ipiv: *mut i32,
            info: *mut i32,
        );
        fn dgetri_(
            n: *const i32,
            a: *mut f64,
            lda: *const i32,
            ipiv: *const i32,
            work: *mut f64,
            lwork: *const i32,
            info: *mut i32,
        );
    }
    unsafe fn gemm(
        ta: u8,
        tb: u8,
        m: i32,
        n: i32,
        k: i32,
        alpha: f64,
        a: &[f64],
        b: &[f64],
        beta: f64,
        c: &mut [f64],
    ) {
        let (lda, ldb, ldc) = (
            if ta == b'N' { m.max(1) } else { k.max(1) },
            if tb == b'N' { k.max(1) } else { n.max(1) },
            m.max(1),
        );
        dgemm_(
            &ta,
            &tb,
            &m,
            &n,
            &k,
            &alpha,
            a.as_ptr(),
            &lda,
            b.as_ptr(),
            &ldb,
            &beta,
            c.as_mut_ptr(),
            &ldc,
        );
    }
    /// exact replica of upstream filter_ (mrtk_mat.c) — column-major throughout
    pub fn filter_lapack(
        x: &[f64],
        p: &[f64],
        h: &[f64],
        v: &[f64],
        r: &[f64],
        n: usize,
        m: usize,
        xp: &mut [f64],
        pp: &mut [f64],
    ) -> bool {
        unsafe {
            let (ni, mi) = (n as i32, m as i32);
            let mut f = vec![0.0; n * m];
            let mut q = r.to_vec();
            let mut k_ = vec![0.0; n * m];
            let mut a_eye = vec![0.0; n * n];
            for i in 0..n {
                a_eye[i + i * n] = 1.0;
            }
            let mut ap = vec![0.0; n * n];
            // F = P*H
            gemm(b'N', b'N', ni, mi, ni, 1.0, p, h, 0.0, &mut f);
            // Q = H'*F + R
            gemm(b'T', b'N', mi, mi, ni, 1.0, h, &f, 1.0, &mut q);
            // invert Q in place
            let mut ipiv = vec![0i32; m];
            let mut info = 0i32;
            dgetrf_(&mi, &mi, q.as_mut_ptr(), &mi, ipiv.as_mut_ptr(), &mut info);
            if info != 0 {
                return false;
            }
            let lwork = m * 16;
            let mut work = vec![0.0; lwork];
            dgetri_(
                &mi,
                q.as_mut_ptr(),
                &mi,
                ipiv.as_ptr(),
                work.as_mut_ptr(),
                &(lwork as i32),
                &mut info,
            );
            if info != 0 {
                return false;
            }
            // K = F*Qinv
            gemm(b'N', b'N', ni, mi, mi, 1.0, &f, &q, 0.0, &mut k_);
            // xp = x + K*v
            xp[..n].copy_from_slice(&x[..n]);
            gemm(b'N', b'N', ni, 1, mi, 1.0, &k_, v, 1.0, xp);
            // A = I - K*H'
            gemm(b'N', b'T', ni, ni, mi, -1.0, &k_, h, 1.0, &mut a_eye);
            // AP = A*P
            gemm(b'N', b'N', ni, ni, ni, 1.0, &a_eye, p, 0.0, &mut ap);
            // Pp = AP*A'
            gemm(b'N', b'T', ni, ni, ni, 1.0, &ap, &a_eye, 0.0, pp);
            // F = K*R ; Pp += F*K'
            gemm(b'N', b'N', ni, mi, mi, 1.0, &k_, r, 0.0, &mut f);
            gemm(b'N', b'T', ni, ni, mi, 1.0, &f, &k_, 1.0, pp);
            true
        }
    }
}

/// fidelity: filter Joseph-form (same as mrtk-rtk)
#[cfg(feature = "lapack-ffi")]
fn filter_backend(
    xs: &[f64],
    ps: &[f64],
    hs: &[f64],
    v: &[f64],
    r: &[f64],
    k: usize,
    m: usize,
    xp: &mut [f64],
    pp: &mut [f64],
) -> bool {
    lapack_ffi::filter_lapack(xs, ps, hs, v, r, k, m, xp, pp)
}

#[cfg(not(feature = "lapack-ffi"))]
fn filter_backend(
    xs: &[f64],
    ps: &[f64],
    hs: &[f64],
    v: &[f64],
    r: &[f64],
    k: usize,
    m: usize,
    xp: &mut [f64],
    pp: &mut [f64],
) -> bool {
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
        return false;
    }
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
    xp.copy_from_slice(xs);
    for a in 0..k {
        for j in 0..m {
            xp[a] += km[a + j * k] * v[j];
        }
    }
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
    pp.fill(0.0);
    for i in 0..k {
        for j in 0..k {
            let mut acc = 0.0;
            for b in 0..k {
                acc += ap[i + b * k] * am[j + b * k];
            }
            pp[i + j * k] = acc;
        }
    }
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
    true
}

/// fidelity: filter Joseph-form (same as mrtk-rtk)
fn filter_update_ordered(
    x: &mut [f64],
    p: &mut [f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    m: usize,
) -> bool {
    let n = x.len();
    // fidelity: mrtk_mat.c filter — state selection requires BOTH nonzero value and
    // positive variance; zero-valued states are excluded even with valid covariance
    let mut ix = Vec::new();
    for i in 0..n {
        if x[i] != 0.0 && p[i + i * n] > 0.0 {
            ix.push(i);
        }
    }
    let k = ix.len();
    if k == 0 {
        return false;
    }
    let mut xs = vec![0.0; k];
    let mut ps = vec![0.0; k * k];
    let mut hs = vec![0.0; k * m];
    for (a, &ii2) in ix.iter().enumerate() {
        xs[a] = x[ii2];
        for (b, &jj) in ix.iter().enumerate() {
            ps[a + b * k] = p[ii2 + jj * n];
        }
        for j in 0..m {
            hs[a + j * k] = h[ii2 + j * n];
        }
    }
    let mut xp = vec![0.0; k];
    let mut pp = vec![0.0; k * k];
    if !filter_backend(&xs, &ps, &hs, v, r, k, m, &mut xp, &mut pp) {
        return false;
    }
    for (a, &ii2) in ix.iter().enumerate() {
        x[ii2] = xp[a];
        for (b, &jj) in ix.iter().enumerate() {
            p[ii2 + jj * n] = pp[a + b * k];
        }
    }
    true
}

/// upstream state order corresponding to the internal ESTG tail layout.
/// Rust stores gradient states after the ambiguity block to preserve the NT=1
/// layout; upstream stores them immediately after ztd. LAPACK factorization is
/// sensitive to that ordering in the ill-conditioned uncombined PPP update, so
/// the arrays are permuted to upstream order for the filter and permuted back.
fn estg_upstream_order(n: usize) -> Option<Vec<usize>> {
    if n != NX + NTG {
        return None;
    }
    let mut order: Vec<usize> = (0..=it()).collect();
    order.push(igrad_n());
    order.push(igrad_e());
    order.extend((it() + 1)..NX);
    debug_assert_eq!(order.len(), n);
    Some(order)
}

pub fn filter_update(
    x: &mut [f64],
    p: &mut [f64],
    h: &[f64],
    v: &[f64],
    r: &[f64],
    m: usize,
) -> bool {
    let n = x.len();
    let Some(order) = estg_upstream_order(n) else {
        return filter_update_ordered(x, p, h, v, r, m);
    };
    let mut xu = vec![0.0; n];
    let mut pu = vec![0.0; n * n];
    let mut hu = vec![0.0; n * m];
    for (u, &ru) in order.iter().enumerate() {
        xu[u] = x[ru];
        for (w, &rw) in order.iter().enumerate() {
            pu[u + w * n] = p[ru + rw * n];
        }
        for j in 0..m {
            hu[u + j * n] = h[ru + j * n];
        }
    }
    if !filter_update_ordered(&mut xu, &mut pu, &hu, v, r, m) {
        return false;
    }
    for (u, &ru) in order.iter().enumerate() {
        x[ru] = xu[u];
        for (w, &rw) in order.iter().enumerate() {
            p[ru + rw * n] = pu[u + w * n];
        }
    }
    true
}

/// iono coefficient. fidelity: C in ppp_res — phase negative, code positive, scaled by (f1/f)^2
/// carrier frequency of a system+slot under the default signal plan.
/// fidelity: sat2freq/freq_num2freq chain — GLONASS adds the per-satellite FDMA
/// channel offset (dfrq*fcn); other systems are plan constants.
fn glo_fcn_raw(ppp: &Ppp, sat: i32) -> i32 {
    let v = ppp.glo_fcn[(sat - 1).max(0) as usize % MAXSAT];
    if v > 0 {
        v - 8
    } else {
        0
    }
}

pub fn freq_of(ppp: &Ppp, sys: NavSys, sat: i32, slot: usize) -> f64 {
    use mrtk_io::sigplan::*;
    let bits = navsys_bits(sys, sat);
    let fn_ = freq_idx2freq_num(bits, slot, None);
    let fcn = if sys == NavSys::Glo {
        glo_fcn_raw(ppp, sat)
    } else {
        0
    };
    freq_num2freq(bits, fn_, fcn, None)
}

/// fidelity: sat2freq in the corr_meas chain — the observed code determines
/// the carrier frequency. Realtime rows enter PPP through packed RINEX codes;
/// absent/unknown codes have no frequency upstream, even when the nominal slot
/// would imply one.
pub fn freq_of_obs(ppp: &Ppp, sys: NavSys, sat: i32, o: &Obs, slot: usize) -> f64 {
    use mrtk_io::sigplan::*;
    let bits = navsys_bits(sys, sat);
    let code = crate::ssr_meas::packed_obs_code(o.code[slot]);
    if code == 0 {
        return 0.0;
    }
    if sys == NavSys::Glo && ppp.glo_fcn[(sat - 1).max(0) as usize % MAXSAT] <= 0 {
        return 0.0;
    }
    let fcn = if sys == NavSys::Glo {
        glo_fcn_raw(ppp, sat)
    } else {
        0
    };
    code2freq(bits, code, fcn, Some(&ppp.opt.sigplan))
}

fn iono_coef(freq: f64, is_phase: bool) -> f64 {
    let c = (FREQ1 / freq) * (FREQ1 / freq);
    if is_phase {
        -c
    } else {
        c
    }
}

/// fidelity: mrtk_ppp.c ppp_varerr — per-measurement base variance.
/// `code_attr` is the RINEX attribute character of the measurement (low byte of obs.code),
/// used for the GPS semi-codeless P(Y) de-weighting (#616); 0 when unknown.
pub fn ppp_varerr(
    sys: NavSys,
    el: f64,
    idx: usize,
    is_phase: bool,
    code_attr: u8,
    opt: &PppOptions,
) -> f64 {
    let mut fact = 1.0;
    if !is_phase {
        fact *= if idx == 0 {
            opt.eratio[0]
        } else {
            opt.eratio[1]
        };
        // fidelity: semi-codeless P(Y) can be much noisier than C1C (#616); GPS only and
        // only outside the iono-free combination, matching the upstream IFLC gate.
        if sys == NavSys::Gps
            && opt.ionoopt != IONOOPT_IFLC
            && matches!(code_attr, b'P' | b'Y' | b'W' | b'D')
        {
            fact *= opt.semicodeless_fact;
        }
    }
    fact *= match sys {
        NavSys::Glo => 1.5, // EFACT_GLO
        NavSys::Sbs => 3.0, // EFACT_SBS
        _ => 1.0,           // GPS/GAL/QZS/CMP/IRN
    };
    if opt.ionoopt == IONOOPT_IFLC {
        fact *= 3.0;
    }
    let a = fact * opt.err[1];
    let b = fact * opt.err[2] / el.sin();
    a * a + b * b
}

/// fidelity: upstream ppp_res postfit rejection chooses the largest raw absolute
/// residual among rows already beyond 4sigma; it does not normalize the finalists.
fn select_postfit_reject(v: &[f64], rvec: &[f64]) -> Option<usize> {
    let mut worst: Option<(usize, f64)> = None;
    for (row, (&vv, &rv)) in v.iter().zip(rvec.iter()).enumerate() {
        if vv.abs() > rv.sqrt() * THRES_REJECT && worst.is_none_or(|(_, w)| vv.abs() > w) {
            worst = Some((row, vv.abs()));
        }
    }
    worst.map(|(row, _)| row)
}

/// fidelity: ppp_res core — build residuals/design/covariance.
/// returns (nv, v, H col-major nx×nv, R diag nv×nv, rr)
#[allow(clippy::type_complexity)]
fn ppp_res(
    ppp: &mut Ppp,
    prefit: bool,
    obs: &[&Obs],
    rs: &[[f64; 3]],
    vel: &[[f64; 3]],
    dts: &[f64],
    var_rs: &[f64],
    x: &[f64],
    dr: &[f64; 3],
    exc: &mut [bool],
    iono_corr: Option<&mrtk_nav::pppiono::PppIonoCorr>,
    ssr: Option<&[mrtk_nav::has::Ssr]>,
) -> (usize, Vec<f64>, Vec<f64>, Vec<f64>, [f64; 3]) {
    let n = obs.len();
    let nx = x.len();
    // fidelity: every upstream ppp_res pass clears usage bits before marking
    // the rows surviving that pass; update_stat consumes only the final pass
    for ssat in &mut ppp.ssat {
        ssat.vsat = [0; NFREQ];
        // fidelity: upstream ppp_res clears the observation-code record for all
        // slots at every pass, while resp/resc intentionally persist unless a
        // newly generated residual overwrites them.
        ssat.code = [0; NOBSSLOT];
    }
    // fidelity: ppp_res consumes the fixed epoch displacement evaluated once
    // by pppos; it deliberately does not re-evaluate tide displacement from the
    // post-filter position passed as x.
    let rr = [x[0] + dr[0], x[1] + dr[1], x[2] + dr[2]];
    let pos = ecef2pos(&rr);
    let mut v = Vec::new();
    let mut msat = Vec::new(); // satellite index per measurement row, for postfit exclusion
    let mut mslot = Vec::new(); // upstream j slot per measurement row, for rejc kind
    let mut h = vec![0.0; nx * (n * NFREQ * 2 + MAXSAT)];
    let mut rvec = Vec::new();
    let mut nv = 0;
    let zazel0 = [0.0f64, std::f64::consts::PI / 2.0];
    for i in 0..n {
        if exc[i] {
            continue;
        }
        let o = obs[i];
        let sat = o.sat;
        let (r0, e) = geodist(&rs[i], &rr);
        if r0 <= 0.0 {
            if std::env::var("PPP_PROBE").is_ok() {
                eprintln!("probe sat{} drop: r0<=0", sat);
            }
            exc[i] = true;
            continue;
        }
        let (el, azel) = satazel(&pos, &e);
        ppp.ssat[(sat - 1) as usize].azel_el = el;
        if std::env::var("PPP_ELMINDBG").is_ok() && EPOCH_NO.with(|e| e.get()) == 1 {
            eprintln!(
                "elmin value {:.4} rad ({:.1} deg)",
                ppp.opt.elmin,
                ppp.opt.elmin.to_degrees()
            );
        }
        if el < ppp.opt.elmin {
            if std::env::var("PPP_PROBE").is_ok() {
                eprintln!("probe sat{} drop: el {:.1} < mask", sat, el.to_degrees());
            }
            exc[i] = true;
            continue;
        }
        /* fidelity: upstream ppp_res accepts only satellites marked valid by
        the epoch's SPP seed (`ssat.vs`). A usable SSR geometry or carrier row
        does not resurrect a satellite rejected/missing in pntpos. */
        if !ppp.ssat[(sat - 1) as usize].vs {
            exc[i] = true;
            continue;
        }
        // fidelity: trop_model_prec — hydrostatic zenith from model, wet residual from state:
        // dtrp = m_h*zhd + m_w*(ztd_state - zhd); H partial dtdx[0] = m_w (wet mapping)
        let mapel = [0.0, el];
        let (m_h, mut m_w) = mrtk_models::atmos::nmf(obs[0].time, &pos, &mapel);
        let zhd = tropmodel(&pos, &zazel0, 0.0);
        let ztd_state = x[it()];
        let mut dtdx = [0.0f64; 3];
        if ppp.opt.tropopt == 4 && x.len() > igrad_e() && el > 0.0 {
            // fidelity: trop_model_prec — m_w += m0*cot(el)*(Gn cos az + Ge sin az);
            // gradient partials scale that coefficient by the wet ztd residual.
            let cotz = 1.0 / el.tan();
            let grad_n = m_w * cotz * azel[0].cos();
            let grad_e = m_w * cotz * azel[0].sin();
            m_w += grad_n * x[igrad_n()] + grad_e * x[igrad_e()];
            dtdx[1] = grad_n * (ztd_state - zhd);
            dtdx[2] = grad_e * (ztd_state - zhd);
        }
        dtdx[0] = m_w;
        let dtrp = m_h * zhd + m_w * (ztd_state - zhd);
        // fidelity: model_phw is evaluated inside every residual pass from the
        // tide-displaced receiver position, not once per epoch from the SPP seed.
        if ppp.opt.phase_windup || std::env::var("PPP_PHW").is_ok() {
            let sv = vel.get(i).copied().unwrap_or([0.0; 3]);
            let rs6 = [rs[i][0], rs[i][1], rs[i][2], sv[0], sv[1], sv[2]];
            let mut phw = ppp.ssat[(sat - 1) as usize].phw;
            phase_windup(ppp.sol_time, &rs6, &rr, &mut phw);
            ppp.ssat[(sat - 1) as usize].phw = phw;
        }
        let (sat_sys0, _) = mrtk_nav::satpos::satsys(sat);
        let antslots = antenna_corrections(ppp, sat, &rs[i], &rr, &e, &azel, i);
        let mut antcorr = [0.0; NOBSSLOT];
        for (f, slotcorr) in antcorr.iter_mut().enumerate() {
            let idx = mrtk_io::sigplan::freq_idx2ant_idx(
                navsys_bits(sat_sys0, sat),
                f,
                Some(&ppp.opt.sigplan),
            );
            *slotcorr = antslots[idx];
        }
        // fidelity: corr_meas returns no-sufficient-data unless the first
        // iono-free pair has both corrected carrier and pseudorange. upstream
        // ppp_res then skips the whole satellite even in uncombined IONOOPT_EST;
        // this is not merely per-row drop semantics.
        if ppp.opt.correction == crate::ssr_meas::CORR_QZS_MADOCA {
            let mut pair_complete = true;
            for f in 0..2 {
                let freq = freq_of_obs(ppp, sat_sys0, sat, o, f);
                let phw = ppp.ssat[(sat - 1) as usize].phw;
                let l = corrected_measurement(ppp, o, f, el, freq, true, phw, antcorr[f], ssr)
                    .unwrap_or(0.0);
                let p = corrected_measurement(ppp, o, f, el, freq, false, 0.0, antcorr[f], ssr)
                    .unwrap_or(0.0);
                if l == 0.0 || p == 0.0 {
                    pair_complete = false;
                    break;
                }
            }
            if !pair_complete {
                continue;
            }
        }
        let iflc = ppp.opt.ionoopt == IONOOPT_IFLC;
        let mut iflc_pair_idx = 1usize;
        let iflc_meas = if iflc {
            let Some((lc, pc, pair_idx)) = iflc_corrected_pair(
                ppp,
                sat_sys0,
                sat,
                o,
                el,
                &antcorr,
                ssr,
                ppp.ssat[(sat - 1) as usize].phw,
            ) else {
                continue;
            };
            iflc_pair_idx = pair_idx;
            Some((lc, pc))
        } else {
            None
        };
        let nmeas = if iflc { 2 } else { NFREQ * 2 };
        for j in 0..nmeas {
            let f = if iflc { 0 } else { j / 2 };
            let is_phase = j % 2 == 0;
            // fidelity: sat2freq — per-system (and per-GLONASS-channel FDMA) frequency;
            // hardcoded GPS FREQ1/FREQ2 scaled GLO carrier phases wrong by up to 1.9%
            // (range-rate-proportional error, not absorbable by the ambiguity state)
            let freq = freq_of_obs(ppp, sat_sys0, sat, o, f);
            if freq == 0.0 {
                continue;
            }
            // fidelity: corr_meas — OSB for the IGS lane, MADOCA SSR biases and
            // validity drops for correction=qzs-madoca. corrected_measurement returns
            // upstream's zeroed-measurement state as None.
            let phw = if is_phase {
                ppp.ssat[(sat - 1) as usize].phw
            } else {
                0.0
            };
            let meas = if let Some((lc, pc)) = iflc_meas {
                if is_phase {
                    lc
                } else {
                    pc
                }
            } else {
                let Some(meas) =
                    corrected_measurement(ppp, o, f, el, freq, is_phase, phw, antcorr[f], ssr)
                else {
                    continue;
                };
                meas
            };
            if std::env::var("PPP_OSBDBG").is_ok() && EPOCH_NO.with(|e| e.get()) == 60 {
                let cc = o.code[f];
                eprintln!(
                    "osbdbg sat{} f{} code={}{} phase={} meas={:.4}",
                    sat,
                    f,
                    (cc >> 8) as u8 as char,
                    (cc & 0xff) as u8 as char,
                    is_phase,
                    meas
                );
            }
            let ccoef = if iflc { 0.0 } else { iono_coef(freq, is_phase) };
            let dion = if iflc {
                0.0
            } else if x[ii(sat)] != 0.0 {
                x[ii(sat)]
            } else {
                if std::env::var("PPP_DEBUG_V").is_ok() || std::env::var("PPP_PROBE").is_ok() {
                    eprintln!("probe sat{} drop: no iono state", sat);
                }
                continue;
            };
            let bias = if is_phase {
                if x[ib(sat, f)] == 0.0 {
                    if std::env::var("PPP_DEBUG_V").is_ok() {
                        eprintln!("skip sat{} f{} no bias", sat, f);
                    }
                    continue;
                }
                x[ib(sat, f)]
            } else {
                0.0
            };
            let cdtr = x[ic(clk_index(sat))];
            if (std::env::var("PPP_DEBUG_V").is_ok()
                || std::env::var("PPP_CMP_AT")
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
                    == EPOCH_NO.with(|e| Some(e.get()))
                || std::env::var("PPP_CMP_TIME").ok().as_deref()
                    == Some(crate::ppp::fmt_time_short(o.time).as_str()))
                && prefit
            {
                let geom = r0 + cdtr - CLIGHT * dts[i];
                let yv0 = meas - (geom + dtrp + ccoef * dion + bias);
                eprintln!(
                    "cmp {} sat{:2} {}{} v={:+.3} meas={:.3} geom={:.3} r0={:.3} dtsm={:.3} cdtr={:.2} dion={:+.3} dtrp={:.3} bias={:+.3}",
                    crate::ppp::fmt_time_short(o.time),
                    sat,
                    if is_phase { "L" } else { "P" },
                    f + 1,
                    yv0,
                    meas,
                    geom,
                    r0,
                    CLIGHT * dts[i],
                    cdtr,
                    dion,
                    dtrp,
                    bias
                );
            }
            // fidelity: model_iono EST — state IS slant iono delay, no mapping function
            let yv = meas - (r0 + cdtr - CLIGHT * dts[i] + dtrp + ccoef * dion + bias);
            /* fidelity: upstream writes the generated residual into shared ssat
            before prefit rejection. Rejected rows therefore remain visible in
            detailed status output even though they never mark vsat/code. */
            if is_phase {
                ppp.ssat[(sat - 1) as usize].resc[f] = yv;
            } else {
                ppp.ssat[(sat - 1) as usize].resp[f] = yv;
            }
            // design row
            let base = nv * nx;
            h[base] = -e[0];
            h[base + 1] = -e[1];
            h[base + 2] = -e[2];
            h[base + ic(clk_index(sat))] = 1.0;
            h[base + it()] = dtdx[0];
            if ppp.opt.tropopt == 4 && x.len() > igrad_e() {
                h[base + igrad_n()] = dtdx[1];
                h[base + igrad_e()] = dtdx[2];
            }
            h[base + ii(sat)] = ccoef;
            if is_phase {
                h[base + ib(sat, f)] = 1.0;
            }
            if std::env::var("PPP_DEBUG_V").is_ok() && !prefit {
                eprintln!(
                    "res sat{:2} {}{} v={:+9.3}",
                    sat,
                    if is_phase { "L" } else { "P" },
                    f + 1,
                    yv
                );
            }
            if std::env::var("PPP_TAGDBG").is_ok() && prefit {
                eprintln!(
                    "tag ep{} sat{} j{} {} yv {:.10e}",
                    EPOCH_NO.with(|e| e.get()),
                    sat,
                    j,
                    if is_phase { "resc" } else { "resp" },
                    yv
                );
            }
            v.push(yv);
            msat.push(i);
            mslot.push(j);
            // variance
            let (sat_sys, _) = mrtk_nav::satpos::satsys(sat);
            if std::env::var("PPP_RESDUMP").is_ok() && prefit {
                eprintln!(
                    "res ep{} sat{} {} res={:.4} el={:.1}",
                    EPOCH_NO.with(|e| e.get()),
                    sat,
                    if is_phase {
                        format!("L{}", f + 1)
                    } else {
                        format!("C{}", f + 1)
                    },
                    yv,
                    el.to_degrees()
                );
            }
            let code_attr = (obs[i].code[f] & 0xFF) as u8;
            let mut var = ppp_varerr(sat_sys, el, f, is_phase, code_attr, &ppp.opt);
            // fidelity: mrtk_ppp.c:1783 — variance adds trop model error SQR(0.01) (vart),
            // uraratio*var_rs (ephemeris) and SQR(C)*vari (zero for IONOOPT_EST).
            var += 0.01 * 0.01; // vart: trop_model_prec EST-ZTD model error SQR(0.01)
            var += ppp.opt.uraratio * var_rs.get(i).copied().unwrap_or(0.0);
            // IONOOPT_EST has vari=0 upstream; C²vari is therefore absent here.
            // fidelity: mrtk_ppp.c:1826 — GLONASS pseudorange measurements carry
            // FDMA channel-dependent inter-frequency biases (~0.6m); upstream inflates
            // the measurement noise instead of estimating a state, keeping the carrier
            // at full weight while the biased code is de-weighted
            if matches!(sat_sys, mrtk_nav::satpos::NavSys::Glo) && !is_phase {
                var += 0.6 * 0.6; // VAR_GLO_IFB
            }
            rvec.push(var);
            // prefit rejection — fidelity: upstream excludes the whole satellite, sticky
            if prefit && ppp.opt.maxinno > 0.0 && yv.abs() > ppp.opt.maxinno {
                exc[i] = true;
                // fidelity: upstream rejc is indexed by measurement kind (j%2),
                // not frequency: slot 0 counts phase rejections, slot 1 code.
                ppp.ssat[(sat - 1) as usize].rejc[usize::from(!is_phase)] += 1;
                v.pop();
                msat.pop();
                mslot.pop();
                rvec.pop();
                continue;
            }
            // fidelity: mrtk_ppp.c:1812 — only phase rows surviving rejection
            // mark the satellite/frequency valid for AR and update_stat.
            if is_phase {
                ppp.ssat[(sat - 1) as usize].vsat[f] = 1;
                // fidelity: ppp_res records the resolved receiver observation
                // code only for a phase row that survives prefit rejection.
                if iflc {
                    /* fidelity: ppp_res #640 — IFLC records slot 0 and the
                    actually paired slot so outsolstat can print code0+codepair. */
                    ppp.ssat[(sat - 1) as usize].code[0] =
                        crate::ssr_meas::packed_obs_code(obs[i].code[0]);
                    ppp.ssat[(sat - 1) as usize].code[iflc_pair_idx] =
                        crate::ssr_meas::packed_obs_code(obs[i].code[iflc_pair_idx]);
                } else {
                    ppp.ssat[(sat - 1) as usize].code[f] =
                        crate::ssr_meas::packed_obs_code(obs[i].code[f]);
                }
            }
            nv += 1;
        }
    }
    // fidelity: upstream postfit rejection — measurements beyond 4sigma are collected; the
    // single worst satellite is excluded and the caller redoes the epoch update from scratch
    if !prefit && std::env::var("PPP_NOREJ").is_err() {
        if let Some(mrow) = select_postfit_reject(&v, &rvec) {
            let si = msat[mrow];
            let sat = obs[si].sat;
            if std::env::var("PPP_DEBUG").is_ok() {
                eprintln!("postfit reject sat{} v={:.3}", sat, v[mrow]);
            }
            exc[si] = true;
            ppp.ssat[(sat - 1) as usize].rejc[mslot[mrow] % 2] += 1;
            return (0, Vec::new(), Vec::new(), Vec::new(), rr);
        }
    }
    // fidelity: ppp_res tail — prefit appends the MADOCA-PPP L6D virtual
    // ionosphere constraints after ordinary measurement rejection and before R
    // assembly. Postfit calls (post!=0 upstream) do not carry these rows.
    if prefit && ppp.opt.ionocorr {
        let rows = crate::iono_corr::const_iono_corr(
            obs,
            iono_corr,
            exc,
            &rr,
            x,
            &ppp.prev_qr,
            &ppp.opt.pppopt,
        );
        for row in 0..rows.nv() {
            let dst = nv * nx;
            for c in 0..NX {
                h[dst + c] = rows.h[row * NX + c];
            }
            v.push(rows.v[row]);
            rvec.push(rows.var[row]);
            nv += 1;
        }
    }

    // assemble R as diagonal
    let mut rmat = vec![0.0; nv * nv];
    for (i2, vv) in rvec.iter().enumerate() {
        rmat[i2 + i2 * nv] = *vv;
    }
    // crop H to nv rows
    let mut hfinal = vec![0.0; nx * nv];
    for col in 0..nv {
        for row in 0..nx {
            hfinal[row + col * nx] = h[row + col * nx];
        }
    }
    if std::env::var("PPP_ROWSAT").is_ok() && prefit {
        let mut us: Vec<i32> = msat.iter().map(|&mi| obs[mi].sat).collect();
        us.sort();
        us.dedup();
        eprintln!("rowsat ep{} {:?}", EPOCH_NO.with(|e| e.get()), us);
    }
    (nv, v, hfinal, rmat, rr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed_code(s: &str) -> u16 {
        let b = s.as_bytes();
        ((b[0] as u16) << 8) | b[1] as u16
    }

    #[test]
    fn ppp_varerr_iflc_triples_factor_and_skips_semicodeless() {
        let mut opt = PppOptions::default();
        opt.ionoopt = IONOOPT_IFLC;
        opt.semicodeless_fact = 10.0;
        let el = std::f64::consts::FRAC_PI_2;
        let got = ppp_varerr(NavSys::Gps, el, 0, false, b'W', &opt);
        let fact = 100.0 * 3.0;
        let want = (fact * opt.err[1]).powi(2) + (fact * opt.err[2]).powi(2);
        assert_eq!(got, want);
    }

    #[test]
    fn iflc_pair_falls_back_to_first_populated_higher_slot() {
        /* fidelity: upstream corr_meas #135 — IGS iono-free PPP pairs slot0
        with slot2 when the nominal slot1 band is absent (F9P Galileo E5b). */
        let mut opt = PppOptions::default();
        opt.ionoopt = IONOOPT_IFLC;
        opt.correction = crate::ssr_meas::CORR_IGS;
        let ppp = Ppp::new(opt);
        let mut o = Obs::default();
        o.sat = 60; // Galileo E01 in canonical numbering
        o.code[0] = packed_code("1C");
        o.code[2] = packed_code("7Q");
        o.l[0] = 100_000_000.0;
        o.p[0] = 20_000_000.0;
        o.l[2] = 110_000_000.0;
        o.p[2] = 20_100_000.0;
        let ant = [0.0; NOBSSLOT];
        let f0 = freq_of_obs(&ppp, NavSys::Gal, 60, &o, 0);
        let f2 = freq_of_obs(&ppp, NavSys::Gal, 60, &o, 2);
        assert!(f0 > 0.0 && f2 > 0.0, "fixture frequencies {f0}/{f2}");
        let (lc, pc, pair) = iflc_corrected_pair(
            &ppp,
            NavSys::Gal,
            60,
            &o,
            60.0f64.to_radians(),
            &ant,
            None,
            0.0,
        )
        .unwrap();
        assert_eq!(pair, 2);
        let c1 = (f0 * f0) / (f0 * f0 - f2 * f2);
        let c2 = -(f2 * f2) / (f0 * f0 - f2 * f2);
        let l0 = o.l[0] * CLIGHT / f0;
        let l2 = o.l[2] * CLIGHT / f2;
        assert!((lc - (c1 * l0 + c2 * l2)).abs() < 1e-9);
        assert!((pc - (c1 * o.p[0] + c2 * o.p[2])).abs() < 1e-9);
    }

    #[test]
    fn iflc_pair_fallback_uses_only_primary_slots() {
        /* upstream corr_meas scans the primary storage slots j<NFREQ for the
        IFLC fallback. Codes spilled into NFREQ..NFREQ+NEXOBS by RINEX priority
        competition are retention-only for this pairing path, not fallback
        candidates. */
        let mut opt = PppOptions::default();
        opt.ionoopt = IONOOPT_IFLC;
        opt.correction = crate::ssr_meas::CORR_IGS;
        let ppp = Ppp::new(opt);
        let mut o = Obs::default();
        o.sat = 1;
        o.code[0] = packed_code("1C");
        o.code[5] = packed_code("1W");
        o.l[0] = 100_000_000.0;
        o.p[0] = 20_000_000.0;
        o.l[5] = 101_000_000.0;
        o.p[5] = 20_100_000.0;
        let ant = [0.0; NOBSSLOT];
        assert!(
            iflc_corrected_pair(&ppp, NavSys::Gps, 1, &o, 1.0, &ant, None, 0.0).is_none(),
            "extended slot 5 must not be an IFLC fallback candidate"
        );

        o.code[4] = packed_code("5X");
        o.l[4] = 102_000_000.0;
        o.p[4] = 20_200_000.0;
        let (_, _, pair) = iflc_corrected_pair(&ppp, NavSys::Gps, 1, &o, 1.0, &ant, None, 0.0)
            .expect("primary slot 4 is inside the upstream NFREQ=5 scan");
        assert_eq!(pair, 4);
    }

    #[test]
    fn ssr_phase_bias_discontinuity_sets_epoch_slip_test() {
        let mut opt = PppOptions::default();
        opt.sateph = 3;
        let mut ppp = Ppp::new(opt);
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = 1;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2W");
        let mut rec = mrtk_nav::has::Ssr::default();
        rec.t0[5].sec = 1000;
        let code = mrtk_io::sigplan::obs2code("1C");
        rec.pbias[(code - 1) as usize] = 0.1;
        rec.discnt[(code - 1) as usize] = 1;
        let mut table = vec![mrtk_nav::has::Ssr::default(); MAXSAT];
        table[0] = rec.clone();

        detslp_ssr(&mut ppp, &[&o], &[1], Some(&table));
        assert_eq!(
            ppp.ssat[0].slip[0], 1,
            "first nonzero indicator is a discontinuity"
        );

        ppp.ssat[0].slip = [0, 0];
        detslp_ssr(&mut ppp, &[&o], &[1], Some(&table));
        assert_eq!(ppp.ssat[0].slip[0], 0, "unchanged indicator does not slip");

        table[0].discnt[(code - 1) as usize] = 2;
        detslp_ssr(&mut ppp, &[&o], &[1], Some(&table));
        assert_eq!(ppp.ssat[0].slip[0], 1, "changed indicator slips");
    }

    #[test]
    fn ssr_phase_bias_discontinuity_requires_ssr_ephemeris_mode() {
        let mut ppp = Ppp::new(PppOptions::default());
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = 1;
        o.code[0] = packed_code("1C");
        let mut rec = mrtk_nav::has::Ssr::default();
        rec.t0[5].sec = 1000;
        let code = mrtk_io::sigplan::obs2code("1C");
        rec.pbias[(code - 1) as usize] = 0.1;
        rec.discnt[(code - 1) as usize] = 1;
        let mut table = vec![mrtk_nav::has::Ssr::default(); MAXSAT];
        table[0] = rec;

        detslp_ssr(&mut ppp, &[&o], &[1], Some(&table));
        assert_eq!(
            ppp.ssat[0].slip[0], 0,
            "upstream only runs detslp_ssr for SSR APC/COM ephemeris modes"
        );
    }

    fn test_los_ecef(rr: &[f64; 3], az_deg: f64, el_deg: f64) -> [f64; 3] {
        let pos = ecef2pos(rr);
        let enu = mrtk_core::coord::xyz2enu(&pos);
        let (az, el) = (az_deg.to_radians(), el_deg.to_radians());
        let v_enu = [el.cos() * az.sin(), el.cos() * az.cos(), el.sin()];
        let mut out = [0.0; 3];
        for i in 0..3 {
            for j in 0..3 {
                out[i] += enu[j * 3 + i] * v_enu[j];
            }
        }
        out
    }

    fn glo_phase_sigma_with_ssr_ura(el_deg: f64) -> f64 {
        let time = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        let rr = [-3_950_159.0, 3_354_560.0, 3_700_470.0];
        let range = 23_254_000.0;
        let e = test_los_ecef(&rr, 20.0, el_deg);
        let rs = [[
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ]];
        let mut o = Obs::default();
        o.time = time;
        o.sat = 39; // R07, whose live MADOCA ST7 URA oracle is 0x1A
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2C");
        o.p[0] = range;
        o.p[1] = range;
        o.l[0] = 120_000_000.0;
        o.l[1] = 94_000_000.0;
        let obs = [&o];
        let mut opt = PppOptions {
            elmin: 10.0f64.to_radians(),
            maxinno: 1e9,
            ..PppOptions::default()
        };
        opt.uraratio = 0.1;
        let mut ppp = Ppp::new(opt);
        ppp.glo_fcn[38] = 13; // upstream frq+8 for R07 channel 5
        ppp.x[0] = rr[0];
        ppp.x[1] = rr[1];
        ppp.x[2] = rr[2];
        ppp.x[ic(clk_index(39))] = 18.0;
        ppp.x[it()] = 2.3;
        ppp.x[ii(39)] = -4.0;
        ppp.x[ib(39, 0)] = -2.0;
        ppp.x[ib(39, 1)] = -9.0;
        let dts = [0.0];
        let var_rs = [mrtk_models::ssrpos::var_urassr(0x1a)];
        let mut exc = [false];
        let x = ppp.x.clone();
        let (nv, _v, _h, rmat, _rr) = ppp_res(
            &mut ppp,
            true,
            &obs,
            &rs,
            &[],
            &dts,
            &var_rs,
            &x,
            &[0.0; 3],
            &mut exc,
            None,
            None,
        );
        assert!(nv >= 3, "synthetic R07 rows nv={nv}");
        rmat[0].sqrt()
    }

    #[test]
    fn ppp_residual_variance_includes_upstream_ssr_uraratio_ephemeris_term() {
        // Direct upstream LG290P trace oracle at the first PPP epoch: R07
        // URA=0x1A gives phase sigma 0.0258 at el13.2 and 0.0173 at el68-class
        // geometry. Without opt->uraratio*var_rs the variances are 1.56e-4 m^2
        // too small and phase is over-weighted through convergence.
        let low = glo_phase_sigma_with_ssr_ura(13.2);
        let high = glo_phase_sigma_with_ssr_ura(68.0);
        assert!(
            (low - 0.025780259111106).abs() < 2e-8,
            "low elevation sigma {low:.12}"
        );
        assert!(
            (high - 0.017315615874725).abs() < 2e-8,
            "high elevation sigma {high:.12}"
        );
    }

    #[test]
    fn udbias_value_matches_upstream_frequency_ratio_arithmetic_bitwise() {
        // Direct upstream C probe with BDS B1I/B3I frequencies. The algebraically
        // equivalent FREQ1-scaled form differs by a few ulps; the PPP covariance
        // is ill-conditioned enough to amplify those ulps through convergence.
        let f0 = 1.561098e9;
        let f1 = 1.26852e9;
        let p0 = 22_345_678.123456789;
        let p1 = 22_345_701.987654321;
        let b0 = udbias_value(
            p0,
            p1,
            22_345_680.555555555,
            22_345_679.444444445,
            f0,
            f1,
            f0,
        );
        let b1 = udbias_value(
            p0,
            p1,
            22_345_691.555555555,
            22_345_690.444444445,
            f0,
            f1,
            f1,
        );
        assert_eq!(b0.to_bits(), 0x40577850a68e1114);
        assert_eq!(b1.to_bits(), 0x4061b3775673088a);
    }

    #[test]
    fn udiono_expired_state_reinitializes_in_the_same_epoch() {
        /* fidelity: upstream udiono_ppp first expires old iono states in a
        separate MAXSAT pass, then scans the epoch and may immediately
        re-initialize the same satellite. Keeping the reset inside the
        per-observation else-branch skips re-initialization for one epoch and
        produces alternating valid/invalid states for a newly rising satellite. */
        let mut opt = PppOptions {
            correction: crate::ssr_meas::CORR_QZS_MADOCA,
            ionoopt: IONOOPT_EST,
            ..PppOptions::default()
        };
        opt.uraratio = 0.1;
        let mut ppp = Ppp::new(opt);
        let sat = 7;
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1_796_365_414,
            frac: 0.0,
        };
        o.sat = sat;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2X");
        o.p[0] = 25_361_643.280;
        o.p[1] = 25_361_642.791;
        o.l[0] = 133_276_350.941;
        o.l[1] = 103_851_701.317;
        let mut rec = mrtk_nav::has::Ssr::default();
        for code in ["1C", "2X"] {
            let c = mrtk_io::sigplan::obs2code(code);
            rec.cbias[(c - 1) as usize] = 0.1;
            rec.pbias[(c - 1) as usize] = 0.01;
            rec.vcbias[(c - 1) as usize] = 1;
            rec.vpbias[(c - 1) as usize] = 1;
        }
        let mut table = vec![mrtk_nav::has::Ssr::default(); MAXSAT];
        table[(sat - 1) as usize] = rec;
        let idx = ii(sat);
        ppp.x[idx] = 0.4;
        ppp.ssat[(sat - 1) as usize].outc[0] = 121;
        let obs = [&o];
        udiono(
            &mut ppp,
            &obs,
            &[sat],
            &[[0.0, 20.0f64.to_radians()]],
            Some(&table),
        );
        assert_ne!(
            ppp.x[idx], 0.0,
            "expired iono state must be re-initialized in the same epoch"
        );
        assert!(
            (ppp.x[idx] - -0.755_860_884_591_917_5).abs() < 1e-12,
            "same-epoch initialization uses the corrected GF code oracle"
        );
    }

    #[test]
    fn prefit_innovation_gate_is_disabled_when_maxinno_is_zero() {
        /* fidelity: upstream gates prefit rejection with opt->maxinno > 0.0.
        A zero value disables the gate entirely rather than rejecting every
        nonzero innovation. */
        let time = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        let rr = [-3_950_159.0, 3_354_560.0, 3_700_470.0];
        let range = 23_254_000.0;
        let e = test_los_ecef(&rr, 20.0, 30.0);
        let rs = [[
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ]];
        let mut o = Obs::default();
        o.time = time;
        o.sat = 39;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2C");
        o.p[0] = range + 100.0;
        o.p[1] = range;
        o.l[0] = 120_000_000.0;
        o.l[1] = 94_000_000.0;
        let obs = [&o];
        let mut opt = PppOptions {
            elmin: 10.0f64.to_radians(),
            maxinno: 0.0,
            ..PppOptions::default()
        };
        opt.uraratio = 0.1;
        let mut ppp = Ppp::new(opt);
        ppp.glo_fcn[38] = 13;
        ppp.x[0] = rr[0];
        ppp.x[1] = rr[1];
        ppp.x[2] = rr[2];
        ppp.x[ic(clk_index(39))] = 18.0;
        ppp.x[it()] = 2.3;
        ppp.x[ii(39)] = -4.0;
        ppp.x[ib(39, 0)] = -2.0;
        ppp.x[ib(39, 1)] = -9.0;
        let dts = [0.0];
        let var_rs = [0.0];
        let mut exc = [false];
        let x = ppp.x.clone();
        let (nv, _v, _h, _rmat, _rr) = ppp_res(
            &mut ppp,
            true,
            &obs,
            &rs,
            &[],
            &dts,
            &var_rs,
            &x,
            &[0.0; 3],
            &mut exc,
            None,
            None,
        );
        assert_eq!(
            nv, 4,
            "maxinno=0 must keep every row despite 100m code innovation"
        );
        assert!(
            !exc[0],
            "satellite must not be excluded when the gate is disabled"
        );
    }

    #[test]
    fn prefit_rejected_phase_row_does_not_mark_vsat() {
        /* fidelity: upstream marks ssat.vsat only after a row survives the
        prefit innovation gate. A rejected carrier row must not reset the bias
        outage counter or count as a used satellite in update_stat. */
        let time = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        let rr = [-3_950_159.0, 3_354_560.0, 3_700_470.0];
        let range = 23_254_000.0;
        let e = test_los_ecef(&rr, 20.0, 30.0);
        let rs = [[
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ]];
        let mut o = Obs::default();
        o.time = time;
        o.sat = 39;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2C");
        o.p[0] = range;
        o.p[1] = range;
        o.l[0] = 120_000_000.0;
        o.l[1] = 94_000_000.0;
        let obs = [&o];
        let mut opt = PppOptions {
            elmin: 10.0f64.to_radians(),
            maxinno: 1.0,
            ..PppOptions::default()
        };
        opt.uraratio = 0.1;
        let mut ppp = Ppp::new(opt);
        ppp.glo_fcn[38] = 13;
        ppp.x[0] = rr[0];
        ppp.x[1] = rr[1];
        ppp.x[2] = rr[2];
        ppp.x[ic(clk_index(39))] = 18.0;
        ppp.x[it()] = 2.3;
        ppp.x[ii(39)] = -4.0;
        ppp.x[ib(39, 0)] = -2.0;
        ppp.x[ib(39, 1)] = -9.0;
        let dts = [0.0];
        let var_rs = [0.0];
        let mut exc = [false];
        let x = ppp.x.clone();
        let (nv, _v, _h, _rmat, _rr) = ppp_res(
            &mut ppp,
            true,
            &obs,
            &rs,
            &[],
            &dts,
            &var_rs,
            &x,
            &[0.0; 3],
            &mut exc,
            None,
            None,
        );
        assert!(exc[0], "the large carrier innovation must be rejected");
        assert_eq!(nv, 0);
        assert_eq!(
            ppp.ssat[(o.sat - 1) as usize].vsat[0],
            0,
            "rejected L1 must not be marked as a valid carrier row"
        );
    }

    #[test]
    fn spp_invalid_satellite_is_excluded_before_residual_rows() {
        /* fidelity: ppp_res rejects a satellite when rtk->ssat.vs is zero even
        if its geometry, SSR position, carrier and pseudorange are otherwise
        usable. vs is owned by the SPP seed, not by the PPP measurement row. */
        let rr = [-3_950_159.0, 3_354_560.0, 3_700_470.0];
        let range = 23_254_000.0;
        let e = test_los_ecef(&rr, 20.0, 30.0);
        let rs = [[
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ]];
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        o.sat = 39;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2C");
        o.p[0] = range;
        o.p[1] = range;
        o.l[0] = 120_000_000.0;
        o.l[1] = 94_000_000.0;
        let obs = [&o];
        let mut opt = PppOptions {
            elmin: 10.0f64.to_radians(),
            maxinno: 0.0,
            ..PppOptions::default()
        };
        opt.uraratio = 0.1;
        let mut ppp = Ppp::new(opt);
        ppp.glo_fcn[38] = 13;
        ppp.ssat[38].vs = false;
        ppp.x[0] = rr[0];
        ppp.x[1] = rr[1];
        ppp.x[2] = rr[2];
        ppp.x[ic(clk_index(39))] = 18.0;
        ppp.x[it()] = 2.3;
        ppp.x[ii(39)] = -4.0;
        ppp.x[ib(39, 0)] = -2.0;
        ppp.x[ib(39, 1)] = -9.0;
        let dts = [0.0];
        let var_rs = [0.0];
        let mut exc = [false];
        let x = ppp.x.clone();
        let (nv, _v, _h, _rmat, _rr) = ppp_res(
            &mut ppp,
            true,
            &obs,
            &rs,
            &[],
            &dts,
            &var_rs,
            &x,
            &[0.0; 3],
            &mut exc,
            None,
            None,
        );
        assert!(exc[0], "SPP-invalid satellite must be marked excluded");
        assert_eq!(nv, 0, "no residual row may be built for vs=0");
    }

    #[test]
    fn clk_index_uses_configured_bds_generation() {
        /* upstream 2026 PRN-reassignment semantics: PRN<=18 is not implicitly
        BDS-2. The LG290P oracle explicitly marks only C09/C10 as BDS-2, so
        C07/C08 must share the BDS-3 clock state; treating them as BDS-2 seeds
        a zero unused clock and creates the observed ~14.3 m prefit offset. */
        mrtk_nav::bds::set_bds2prn(None);
        assert_eq!(clk_index(112), 3, "C07 defaults to BDS-3 clock");
        mrtk_nav::bds::set_bds2prn(Some("C09,C10"));
        assert_eq!(clk_index(112), 3, "configured C07 remains BDS-3 clock");
        assert_eq!(clk_index(114), 6, "configured C09 uses BDS-2 clock");
        mrtk_nav::bds::set_bds2prn(None);
    }

    #[test]
    fn udiono_zero_ssat_elevation_uses_five_degree_clamp_not_current_fallback() {
        /* fidelity: upstream process noise reads ssat.azel unconditionally and
        applies MAX(el,5deg). A zero SPP elevation is not replaced by the PPP
        residual geometry for the current epoch. */
        let mut ppp = Ppp::new(PppOptions::default());
        ppp.tt = 1.0;
        let sat = 1;
        let idx = ii(sat);
        ppp.x[idx] = 0.4;
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = sat;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2W");
        let before = ppp.p[idx + idx * NX];
        udiono(
            &mut ppp,
            &[&o],
            &[sat],
            &[[0.0, 80.0f64.to_radians()]],
            None,
        );
        let expected = before + (ppp.opt.prn[1] / 5.0f64.to_radians().sin()).powi(2) * ppp.tt.abs();
        assert!(
            (ppp.p[idx + idx * NX] - expected).abs() < 1e-15,
            "zero ssat elevation must clamp at 5deg: got {:.15e} expected {expected:.15e}",
            ppp.p[idx + idx * NX]
        );
    }

    #[test]
    fn udiono_initialization_honors_detected_slip_flags() {
        /* fidelity: upstream initializes ionp but suppresses phase-derived
        ionc when either detector-chain slip bit is set. LLI is only one of
        several detectors feeding those bits. */
        let mut ppp = Ppp::new(PppOptions::default());
        let sat = 1;
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = sat;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2W");
        o.p = [
            22_000_000.0,
            22_000_100.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        let sys = mrtk_nav::satpos::satsys(sat).0;
        let f0 = freq_of_obs(&ppp, sys, sat, &o, 0);
        let f1 = freq_of_obs(&ppp, sys, sat, &o, 1);
        o.l = [
            o.p[0] * f0 / CLIGHT,
            o.p[1] * f1 / CLIGHT,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        ppp.ssat[(sat - 1) as usize].slip[0] = 1;
        udiono(
            &mut ppp,
            &[&o],
            &[sat],
            &[[0.0, 30.0f64.to_radians()]],
            None,
        );
        assert_ne!(ppp.x[ii(sat)], 0.0, "code iono state still initializes");
        assert_eq!(
            ppp.ssat[(sat - 1) as usize].ionc,
            0.0,
            "detected slip suppresses initial phase-derived ionc"
        );
    }

    #[test]
    fn ppp_res_updates_phase_windup_from_displaced_receiver() {
        /* fidelity: model_phw runs inside every ppp_res pass using rr=x+dr.
        Keeping only the epoch-entry rr0 value misses the solid-tide displacement
        and post-filter receiver movement at the nanometer level. */
        let time = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        let rr0 = [-3_950_159.0, 3_354_560.0, 3_700_470.0];
        let range = 23_254_000.0;
        let e = test_los_ecef(&rr0, 20.0, 30.0);
        let rs = [[
            rr0[0] + range * e[0],
            rr0[1] + range * e[1],
            rr0[2] + range * e[2],
        ]];
        let vel = [[-700.0, 1200.0, 2400.0]];
        let mut o = Obs::default();
        o.time = time;
        o.sat = 39;
        let obs = [&o];
        let mut opt = PppOptions {
            elmin: 10.0f64.to_radians(),
            phase_windup: true,
            tidecorr: true,
            ..PppOptions::default()
        };
        opt.maxinno = 0.0;
        let mut ppp = Ppp::new(opt);
        ppp.x[0] = rr0[0];
        ppp.x[1] = rr0[1];
        ppp.x[2] = rr0[2];
        let x = ppp.x.clone();
        let dr = [0.123456, -0.054321, 0.067891];
        let rr_geom = [x[0] + dr[0], x[1] + dr[1], x[2] + dr[2]];
        let rs6 = [
            rs[0][0], rs[0][1], rs[0][2], vel[0][0], vel[0][1], vel[0][2],
        ];
        let sol_time = time.timeadd(-0.001);
        ppp.sol_time = sol_time;
        let mut expected = 0.0;
        phase_windup(sol_time, &rs6, &rr_geom, &mut expected);
        let dts = [0.0];
        let var_rs = [0.0];
        let mut exc = [false];
        let (_nv, _v, _h, _r, _rr) = ppp_res(
            &mut ppp, true, &obs, &rs, &vel, &dts, &var_rs, &x, &dr, &mut exc, None, None,
        );
        assert_eq!(
            ppp.ssat[38].phw.to_bits(),
            expected.to_bits(),
            "phase windup must be evaluated in ppp_res at the displaced receiver"
        );
    }

    #[test]
    fn postfit_reject_selects_largest_raw_residual() {
        /* fidelity oracle: once rows pass the 4sigma collection gate, upstream
        compares fabs(v), not v/sigma. Here row 0 has the larger raw residual
        while row 1 has the larger normalized ratio. */
        let v = [5.0, 4.1];
        let rvec = [1.0, 0.25];
        assert_eq!(select_postfit_reject(&v, &rvec), Some(0));
    }

    #[test]
    fn ppp_res_marks_low_elevation_excluded() {
        /* fidelity: upstream ppp_res sets exc[i] before continuing when the
        satellite is geometrically unavailable or below the elevation mask.
        The flag must reach the MADOCA virtual-ionosphere constraint pass;
        merely skipping the measurement rows is observably different. */
        let rr0 = [-3_950_159.0, 3_354_560.0, 3_700_470.0];
        let range = 23_254_000.0;
        let e = test_los_ecef(&rr0, 20.0, 5.0);
        let rs = [[
            rr0[0] + range * e[0],
            rr0[1] + range * e[1],
            rr0[2] + range * e[2],
        ]];
        let vel = [[0.0; 3]];
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        o.sat = 39;
        let obs = [&o];
        let mut opt = PppOptions::default();
        opt.elmin = 10.0f64.to_radians();
        let mut ppp = Ppp::new(opt);
        ppp.x[0] = rr0[0];
        ppp.x[1] = rr0[1];
        ppp.x[2] = rr0[2];
        let x = ppp.x.clone();
        let dts = [0.0];
        let var_rs = [0.0];
        let mut exc = [false];
        let _ = ppp_res(
            &mut ppp, true, &obs, &rs, &vel, &dts, &var_rs, &x, &[0.0; 3], &mut exc, None, None,
        );
        assert!(exc[0], "below-mask satellite must be marked excluded");
    }

    #[test]
    fn udpos_static_preserves_position_and_random_walks_covariance() {
        /* fidelity/red evidence: the IGS ppp-static forward probe showed a
        0.64 m second-epoch height transient when udpos reset static positions
        from the noisy SPP seed every epoch. upstream keeps the estimated
        position and only adds prn[5]^2*dt position process noise. */
        let mut opt = PppOptions::default();
        opt.mode = PMODE_PPP_STATIC;
        opt.prn[5] = 0.01;
        let mut ppp = Ppp::new(opt);
        let rr0 = [-3_959_400.0, 3_110_000.0, 3_800_000.0];
        let rr1 = [-3_959_401.0, 3_110_001.0, 3_800_001.0];
        for i in 0..3 {
            initx(&mut ppp.x, &mut ppp.p, rr0[i], 0.5, i);
        }
        ppp.tt = 30.0;
        udpos(&mut ppp, &rr1);
        for i in 0..3 {
            assert_eq!(ppp.x[i], rr0[i], "static position state reset");
            let want = 0.5 + 0.01 * 0.01 * 30.0;
            assert!(
                (ppp.p[i + i * ppp.x.len()] - want).abs() < 1e-12,
                "static covariance missing upstream process noise"
            );
        }
    }

    #[test]
    fn udpos_fixed_constrains_position_to_ru() {
        let mut opt = PppOptions::default();
        opt.mode = PMODE_PPP_FIXED;
        opt.ru = [1.0, 2.0, 3.0];
        let mut ppp = Ppp::new(opt);
        udpos(&mut ppp, &[10.0, 20.0, 30.0]);
        for i in 0..3 {
            assert_eq!(ppp.x[i], ppp.opt.ru[i]);
            assert_eq!(ppp.p[i + i * ppp.x.len()], 1e-8);
        }
    }

    #[test]
    fn udclk_roundtrips_metre_seed_through_upstream_solution_seconds() {
        /* fidelity: estpos writes sol.dtr=x/CLIGHT in seconds and udclk_ppp
        seeds CLIGHT*(dtr[0]+dtr[i]). Flattening that to a metre-space sum or
        dropping the inverse round trip changes the seed by ulps. */
        let mut ppp = Ppp::new(PppOptions::default());
        let mut dtr = [0.0; NC];
        dtr[0] = f64::from_bits(0xc04a633da39e124c);
        dtr[1] = f64::from_bits(0xc0330bb17a1dcc66);
        udclk(&mut ppp, &dtr);
        let expected0 = CLIGHT * (dtr[0] / CLIGHT);
        let expected1 = CLIGHT * ((dtr[0] / CLIGHT) + (dtr[1] / CLIGHT));
        assert_eq!(ppp.x[ic(0)].to_bits(), expected0.to_bits());
        assert_eq!(ppp.x[ic(1)].to_bits(), expected1.to_bits());
        assert_ne!(ppp.x[ic(0)].to_bits(), dtr[0].to_bits());
        assert_ne!(ppp.x[ic(1)].to_bits(), (dtr[0] + dtr[1]).to_bits());
    }

    #[test]
    fn ppp_epoch_interval_uses_clock_adjusted_solution_time() {
        /* fidelity: rtkpos computes rtk->tt from sol.time, and estpos has
        already shifted sol.time by -x[3]/CLIGHT. Raw observation epochs alone
        miss the receiver-clock adjustment. */
        let mut ppp = Ppp::new(PppOptions::default());
        let t0 = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        let t1 = t0.timeadd(1.0);
        let obs: [&Obs; 0] = [];
        let dtr0 = [0.0; NC];
        let mut dtr1 = [0.0; NC];
        dtr1[0] = 0.25 * CLIGHT;
        let none: Option<&[mrtk_nav::has::Ssr]> = None;
        let _ = ppp_epoch(
            &mut ppp,
            t0,
            &obs,
            &[],
            &[],
            &[],
            &[],
            &[0.0; 3],
            &dtr0,
            None,
            none,
        );
        let _ = ppp_epoch(
            &mut ppp,
            t1,
            &obs,
            &[],
            &[],
            &[],
            &[],
            &[0.0; 3],
            &dtr1,
            None,
            none,
        );
        let sol0 = t0.timeadd(-dtr0[0] / CLIGHT);
        let sol1 = t1.timeadd(-dtr1[0] / CLIGHT);
        assert_eq!(
            ppp.tt.to_bits(),
            sol1.timediff(&sol0).to_bits(),
            "process-noise interval must use clock-adjusted SPP solution times"
        );
    }

    #[test]
    fn ppp_res_uses_epoch_fixed_tide_displacement() {
        /* fidelity: pppos evaluates tidedisp once from the temporal pre-epoch
        state and passes that fixed dr into every prefit/postfit residual pass.
        A post-filter x must be displaced by the epoch dr, not by tide(x). */
        let mut ppp = Ppp::new(PppOptions::default());
        ppp.opt.tidecorr = true;
        ppp.x[0] = -3_950_159.0;
        ppp.x[1] = 3_354_560.0;
        ppp.x[2] = 3_700_470.0;
        let mut x = ppp.x.clone();
        x[0] += 1.0;
        let dr = [0.123456, -0.054321, 0.067891];
        let obs: [&Obs; 0] = [];
        let mut exc: [bool; 0] = [];
        let (_nv, _v, _h, _r, rr) = ppp_res(
            &mut ppp,
            true,
            &obs,
            &[],
            &[],
            &[],
            &[],
            &x,
            &dr,
            &mut exc,
            None,
            None,
        );
        for i in 0..3 {
            assert_eq!(
                rr[i].to_bits(),
                (x[i] + dr[i]).to_bits(),
                "residual receiver position must use the epoch-fixed tide displacement"
            );
        }
    }

    #[test]
    fn ppp_res_clears_vsat_before_marking_current_rows() {
        /* fidelity: upstream ppp_res clears ssat.vsat at every residual pass;
        stale usage bits must not survive into update_stat when a satellite or
        frequency disappears. */
        let mut ppp = Ppp::new(PppOptions::default());
        ppp.ssat[0].vsat[0] = 1;
        let obs: [&Obs; 0] = [];
        let mut exc: [bool; 0] = [];
        let x = ppp.x.clone();
        let (_nv, _v, _h, _r, _rr) = ppp_res(
            &mut ppp,
            true,
            &obs,
            &[],
            &[],
            &[],
            &[],
            &x,
            &[0.0; 3],
            &mut exc,
            None,
            None,
        );
        assert_eq!(
            ppp.ssat[0].vsat[0], 0,
            "each residual pass starts by clearing stale vsat bits"
        );
    }

    #[test]
    fn udbias_observation_code_change_marks_frequency_slip() {
        /* fidelity: detslp_code — once a nonzero previous code exists, changing
        the resolved observation code marks that frequency slipped. */
        let mut ppp = Ppp::new(PppOptions::default());
        let sat = 1;
        let mut o1 = Obs::default();
        o1.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o1.sat = sat;
        o1.code[0] = packed_code("1C");
        o1.code[1] = packed_code("2W");
        let mut o2 = o1;
        o2.time = o1.time.timeadd(1.0);
        o2.code[0] = packed_code("1P");
        udbias(&mut ppp, &[&o1], &[sat], None);
        assert_eq!(ppp.ssat[(sat - 1) as usize].slip[0], 0);
        udbias(&mut ppp, &[&o2], &[sat], None);
        assert_eq!(
            ppp.ssat[(sat - 1) as usize].slip[0],
            1,
            "1C->1P must mark the L1 slip bit"
        );
    }

    #[test]
    fn udbias_mw_jump_marks_both_frequency_slips() {
        /* fidelity: detslp_mw marks slip[0] and slip[f]; a pseudorange-only
        jump can trip MW while the geometry-free phase combination is quiet. */
        let mut ppp = Ppp::new(PppOptions::default());
        let sat = 1;
        let mut o1 = Obs::default();
        o1.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o1.sat = sat;
        o1.code[0] = packed_code("1C");
        o1.code[1] = packed_code("2W");
        o1.p = [
            22_000_000.0,
            22_000_000.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        let sys = mrtk_nav::satpos::satsys(sat).0;
        let f0 = freq_of_obs(&ppp, sys, sat, &o1, 0);
        let f1 = freq_of_obs(&ppp, sys, sat, &o1, 1);
        o1.l = [
            (o1.p[0] + 5.0) * f0 / CLIGHT,
            (o1.p[1] + 5.0) * f1 / CLIGHT,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        udbias(&mut ppp, &[&o1], &[sat], None);
        assert_ne!(ppp.x[ib(sat, 0)], 0.0);

        let mut o2 = o1;
        o2.time = o1.time.timeadd(1.0);
        o2.p[1] -= 30.0;
        udbias(&mut ppp, &[&o2], &[sat], None);
        assert_eq!(
            ppp.ssat[(sat - 1) as usize].slip,
            [1, 1],
            "MW jump must mark both frequency slip bits in the same epoch"
        );
    }

    #[test]
    fn udbias_slip_without_valid_corrected_measurement_preserves_prior_bias() {
        /* fidelity: upstream does not pre-clear a slipped bias. It rewrites the
        state only when corr_meas yielded a usable bias in the same epoch; an
        invalid SSR correction leaves the prior state untouched. */
        let mut opt = PppOptions {
            correction: crate::ssr_meas::CORR_QZS_MADOCA,
            ..PppOptions::default()
        };
        opt.uraratio = 0.1;
        let mut ppp = Ppp::new(opt);
        let sat = 7;
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = sat;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2X");
        o.p = [
            22_000_000.0,
            22_000_000.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        let sys = mrtk_nav::satpos::satsys(sat).0;
        let f0 = freq_of_obs(&ppp, sys, sat, &o, 0);
        let f1 = freq_of_obs(&ppp, sys, sat, &o, 1);
        o.l = [
            (o.p[0] + 5.0) * f0 / CLIGHT,
            (o.p[1] + 5.0) * f1 / CLIGHT,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        let mut rec = mrtk_nav::has::Ssr::default();
        for code in ["1C", "2X"] {
            let c = mrtk_io::sigplan::obs2code(code);
            rec.cbias[(c - 1) as usize] = 0.1;
            rec.pbias[(c - 1) as usize] = 0.01;
            rec.vcbias[(c - 1) as usize] = 1;
            rec.vpbias[(c - 1) as usize] = 1;
        }
        let mut table = vec![mrtk_nav::has::Ssr::default(); MAXSAT];
        table[(sat - 1) as usize] = rec;
        udbias(&mut ppp, &[&o], &[sat], Some(&table));
        let prior = ppp.x[ib(sat, 0)];
        assert_ne!(prior, 0.0);

        let mut slipped = o;
        slipped.time = o.time.timeadd(1.0);
        slipped.lli[0] = 1;
        udbias(&mut ppp, &[&slipped], &[sat], None);
        assert_eq!(
            ppp.x[ib(sat, 0)],
            prior,
            "invalid correction means no reinitialization, so upstream keeps the prior bias"
        );
    }

    #[test]
    fn udbias_expires_phase_bias_after_configured_maxout() {
        /* fidelity: upstream udbias_ppp increments outc for every satellite
        and expires when it exceeds opt.maxout (prcopt default 5). */
        let mut ppp = Ppp::new(PppOptions::default());
        let sat = 1;
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = sat;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2W");
        ppp.x[ib(sat, 0)] = 4.0;
        ppp.p[ib(sat, 0) + ib(sat, 0) * NX] = 1.0;
        ppp.ssat[(sat - 1) as usize].outc[0] = 5;
        udbias(&mut ppp, &[&o], &[sat], None);
        assert_eq!(
            ppp.x[ib(sat, 0)],
            0.0,
            "sixth outage epoch must expire the phase bias under maxout=5"
        );
    }

    #[test]
    fn udbias_expiry_prepass_covers_satellites_absent_from_the_epoch() {
        /* fidelity: upstream expiry is a separate MAXSAT pass before scanning
        observations, so a missing satellite ages out even when absent. */
        let mut ppp = Ppp::new(PppOptions::default());
        let absent = 1;
        let observed = 2;
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = observed;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2W");
        ppp.x[ib(absent, 0)] = 4.0;
        ppp.ssat[(absent - 1) as usize].outc[0] = 5;
        udbias(&mut ppp, &[&o], &[observed], None);
        assert_eq!(
            ppp.x[ib(absent, 0)],
            0.0,
            "upstream expires absent satellites in the MAXSAT prepass"
        );
    }

    #[test]
    fn udbias_bias_init_uses_actual_slot_frequency_ratio() {
        /* fidelity: upstream udbias_ppp computes ion =
        (P1-P2)/(1-(freq1/freq2)^2) with the satellite's actual slot
        frequencies. Only udiono uses the constant GPS-L1 reference. */
        let mut ppp = Ppp::new(PppOptions::default());
        let sat = 39; // R07
        ppp.glo_fcn[(sat - 1) as usize] = 13; // upstream frq+8 for channel +5
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = sat;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2C");
        o.p[0] = 22_000_000.0;
        o.p[1] = 22_000_001.0;
        let sys = mrtk_nav::satpos::satsys(sat).0;
        let f0 = freq_of_obs(&ppp, sys, sat, &o, 0);
        let f1 = freq_of_obs(&ppp, sys, sat, &o, 1);
        assert!(f0 > 0.0 && f1 > 0.0, "GLO frequency oracle available");
        o.l[0] = o.p[0] * f0 / CLIGHT;
        o.l[1] = o.p[1] * f1 / CLIGHT;

        udbias(&mut ppp, &[&o], &[sat], None);

        let ion = (o.p[0] - o.p[1]) / (1.0 - (f0 / f1) * (f0 / f1));
        let expected = 2.0 * ion;
        assert!(
            (ppp.x[ib(sat, 0)] - expected).abs() < 1e-9,
            "f0 bias {} must use actual GLO frequency-ratio oracle {expected}",
            ppp.x[ib(sat, 0)]
        );
    }

    #[test]
    fn dot3_accumulates_upstream_reverse_order() {
        let forward_sensitive = [1e16, -1e16, 1.0];
        let ones = [1.0, 1.0, 1.0];
        assert_eq!(dot3(forward_sensitive, ones), 0.0);
    }

    #[test]
    fn norm3_accumulates_upstream_reverse_order() {
        let forward_sensitive = [
            1.1833118381669018e16,
            831655345547.8058,
            1.1876493732888615e19,
        ];
        assert_eq!(norm3(forward_sensitive), 1.18764996278379049e19);
    }

    #[test]
    fn udbias_gf_uses_upstream_cycle_difference_before_metric_scaling() {
        /* fidelity: upstream gfmeas returns (L0/f0-L1/f1)*CLIGHT. Forming
        each carrier in metres before subtracting is algebraically equivalent
        but rounds differently and perturbs later slip differences. */
        let mut ppp = Ppp::new(PppOptions::default());
        let mut o = Obs::default();
        o.time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        o.sat = 1;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2W");
        o.p = [
            22_000_000.0,
            22_000_100.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        o.l = [
            115_000_000.0,
            90_000_000.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];

        udbias(&mut ppp, &[&o], &[1], None);

        let expected = (o.l[0] / FREQ1 - o.l[1] / mrtk_nav::has::FREQ2) * CLIGHT;
        assert_eq!(ppp.ssat[0].gf[1], expected);
    }

    #[test]
    fn udbias_honors_configured_gf_slip_threshold() {
        let mut opt = PppOptions::default();
        opt.thresslip = 0.15;
        let mut ppp = Ppp::new(opt);
        let time = Gtime {
            sec: 1000,
            frac: 0.0,
        };
        let mut o1 = Obs::default();
        o1.time = time;
        o1.sat = 1;
        o1.code[0] = packed_code("1C");
        o1.code[1] = packed_code("2W");
        o1.p = [
            22_000_000.0,
            22_000_100.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        o1.l = [
            115_000_000.0,
            90_000_000.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        let mut o2 = o1;
        o2.time = time.timeadd(1.0);
        /* raise the L1 geometric-free combination by 0.10 m: below the
        configured 0.15 m threshold but above the upstream default 0.05 m */
        o2.l[0] += 0.10 * FREQ1 / CLIGHT;

        udbias(&mut ppp, &[&o1], &[1], None);
        assert_eq!(ppp.ssat[0].slip, [0, 0]);
        udbias(&mut ppp, &[&o2], &[1], None);
        assert_eq!(
            ppp.ssat[0].slip,
            [0, 0],
            "0.10 m GF jump must not slip when thresslip=0.15"
        );
    }
    #[test]
    fn udtrop_estg_initializes_and_processes_gradient_states() {
        let mut opt = PppOptions::default();
        opt.tropopt = 4;
        opt.prn[2] = 1e-4;
        let mut ppp = Ppp::new(opt);
        assert_eq!(ppp.x.len(), NX + 2);
        let time = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        let rr = [-3_950_159.0, 3_354_560.0, 3_700_470.0];
        udtrop(&mut ppp, time, &rr);
        let nx = ppp.x.len();
        for i in [igrad_n(), igrad_e()] {
            assert_eq!(ppp.x[i], 1e-6);
            assert_eq!(ppp.p[i + i * nx], VAR_GRA);
        }
        // Force a nonzero ztd memory: the synthetic high-altitude fixture is
        // outside sbstropcorr's valid height range and therefore initializes zero.
        ppp.x[it()] = 2.3;
        ppp.tt = 10.0;
        udtrop(&mut ppp, time.timeadd(10.0), &rr);
        let q = (1e-4 * 0.1) * (1e-4 * 0.1) * 10.0;
        for i in [igrad_n(), igrad_e()] {
            assert!((ppp.p[i + i * nx] - (VAR_GRA + q)).abs() < 1e-18);
        }
    }

    #[test]
    fn udtrop_est_ztd_keeps_legacy_state_layout() {
        let ppp = Ppp::new(PppOptions::default());
        assert_eq!(ppp.x.len(), NX);
    }

    fn one_sat_residual_fixture(
        maxinno: f64,
    ) -> (Ppp, Obs, [[f64; 3]; 1], [[f64; 3]; 1], [f64; 1], [f64; 1]) {
        let time = Gtime {
            sec: 1_796_365_216,
            frac: 0.0,
        };
        let rr = [-3_950_159.0, 3_354_560.0, 3_700_470.0];
        let range = 23_254_000.0;
        let e = test_los_ecef(&rr, 20.0, 60.0);
        let rs = [[
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ]];
        let mut o = Obs::default();
        o.time = time;
        o.sat = 1;
        o.code[0] = packed_code("1C");
        o.code[1] = packed_code("2W");
        o.p[0] = range;
        o.p[1] = range;
        o.l[0] = 120_000_000.0;
        o.l[1] = 94_000_000.0;
        o.snr[0] = 45.6;
        o.snr[1] = 34.5;
        let opt = PppOptions {
            elmin: 10.0f64.to_radians(),
            maxinno,
            ..PppOptions::default()
        };
        let mut ppp = Ppp::new(opt);
        ppp.x[0] = rr[0];
        ppp.x[1] = rr[1];
        ppp.x[2] = rr[2];
        ppp.x[it()] = 2.3;
        ppp.x[ii(1)] = -4.0;
        ppp.x[ib(1, 0)] = -2.0;
        ppp.x[ib(1, 1)] = -9.0;
        (ppp, o, rs, [[0.0; 3]], [0.0], [0.0])
    }

    #[test]
    fn ppp_res_estg_writes_gradient_design_columns() {
        let (base, o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e9);
        let mut opt = base.opt.clone();
        opt.tropopt = 4;
        let mut ppp = Ppp::new(opt);
        ppp.x[..NX].copy_from_slice(&base.x);
        ppp.x[igrad_n()] = 0.01;
        ppp.x[igrad_e()] = -0.02;
        let x = ppp.x.clone();
        let obs = [&o];
        let mut exc = [false];
        let (nv, _v, h, _r, rr) = ppp_res(
            &mut ppp, true, &obs, &rs, &vel, &dts, &var_rs, &x, &[0.0; 3], &mut exc, None, None,
        );
        assert!(nv >= 4, "nv={nv}");
        let nx = x.len();
        let pos = ecef2pos(&rr);
        let mut los = [rs[0][0] - rr[0], rs[0][1] - rr[1], rs[0][2] - rr[2]];
        let nrm = (los[0] * los[0] + los[1] * los[1] + los[2] * los[2]).sqrt();
        for v in &mut los {
            *v /= nrm;
        }
        let (el, azel) = satazel(&pos, &los);
        let (m_h, mut m_w) = mrtk_models::atmos::nmf(o.time, &pos, &[0.0, el]);
        let zhd = tropmodel(&pos, &[0.0, std::f64::consts::PI / 2.0], 0.0);
        let cotz = 1.0 / el.tan();
        let grad_n = m_w * cotz * azel[0].cos();
        let grad_e = m_w * cotz * azel[0].sin();
        m_w += grad_n * 0.01 + grad_e * -0.02;
        let wet = x[it()] - zhd;
        let _ = m_h;
        for row in 0..4 {
            let baseidx = row * nx;
            assert!((h[baseidx + it()] - m_w).abs() < 1e-12);
            assert!((h[baseidx + igrad_n()] - grad_n * wet).abs() < 1e-12);
            assert!((h[baseidx + igrad_e()] - grad_e * wet).abs() < 1e-12);
        }
    }

    fn run_one_sat_prefit(
        ppp: &mut Ppp,
        o: &Obs,
        rs: &[[f64; 3]; 1],
        vel: &[[f64; 3]; 1],
        dts: &[f64; 1],
        var_rs: &[f64; 1],
    ) -> (usize, Vec<f64>, [bool; 1]) {
        let obs = [o];
        let x = ppp.x.clone();
        let mut exc = [false];
        let (nv, v, _h, _r, _rr) = ppp_res(
            ppp, true, &obs, rs, vel, dts, var_rs, &x, &[0.0; 3], &mut exc, None, None,
        );
        (nv, v, exc)
    }

    #[test]
    fn freq_of_obs_uses_configured_bds2_generation() {
        /* upstream b9bf oracle: sat114(C09), code 1C; BDS-3 SYS_CMP gives
        1575420000 Hz, configured BDS-2 SYS_BD2 gives 0 because the BDS-2
        signal table has no L1C band. */
        let ppp = Ppp::new(PppOptions::default());
        let mut o = Obs::default();
        o.sat = 114;
        o.code[0] = packed_code("1C");
        mrtk_nav::bds::set_bds2prn(Some("C09"));
        let f = freq_of_obs(&ppp, NavSys::Cmp, 114, &o, 0);
        mrtk_nav::bds::set_bds2prn(None);
        assert_eq!(f, 0.0);
    }

    #[test]
    fn ppp_res_subjects_measurements_to_satellite_pco_projection() {
        let (mut base, o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e9);
        let (_, v0, _) = run_one_sat_prefit(&mut base, &o, &rs, &vel, &dts, &var_rs);

        let (mut ppp, o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e9);
        ppp.opt.satellite_pcv = true;
        let rr = [ppp.x[0], ppp.x[1], ppp.x[2]];
        let dx = [rs[0][0] - rr[0], rs[0][1] - rr[1], rs[0][2] - rr[2]];
        let norm = (dx[0] * dx[0] + dx[1] * dx[1] + dx[2] * dx[2]).sqrt();
        let los = [dx[0] / norm, dx[1] / norm, dx[2] / norm];
        let mut row = [[0.0; 3]; mrtk_io::sigplan::NFREQPCV];
        row[0] = los;
        row[1] = los; // unit projection: exactly 1 m on both GPS L1/L2 ANTEX slots
        ppp.sat_pco = Some(vec![row]);
        let (_, v1, _) = run_one_sat_prefit(&mut ppp, &o, &rs, &vel, &dts, &var_rs);
        for k in 0..4 {
            assert!(
                ((v1[k] - v0[k]) + 1.0).abs() < 1e-9,
                "row {k} correction shift {} must be -1 m",
                v1[k] - v0[k]
            );
        }
    }

    #[test]
    fn ppp_res_commits_residuals_vsat_and_observation_codes() {
        let (mut ppp, o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e9);
        let (nv, v, exc) = run_one_sat_prefit(&mut ppp, &o, &rs, &vel, &dts, &var_rs);
        assert_eq!(nv, 4, "fixture must form both frequencies' phase/code rows");
        assert!(!exc[0]);
        let ssat = ppp.ssat[0];
        assert_eq!(ssat.resc[0], v[0]);
        assert_eq!(ssat.resp[0], v[1]);
        assert_eq!(ssat.resc[1], v[2]);
        assert_eq!(ssat.resp[1], v[3]);
        assert_eq!(ssat.vsat, [1, 1]);
        assert_eq!(
            ssat.code[..2],
            [
                mrtk_io::sigplan::obs2code("1C"),
                mrtk_io::sigplan::obs2code("2W")
            ]
        );
    }

    #[test]
    fn ppp_res_applies_upstream_l1_row_snrmask_to_measurements() {
        /* fidelity: corr_meas — PPP applies the rover SNR mask before antenna/
        bias correction. Upstream passes frequency index 0 for every slot here,
        so the L1 mask row governs the whole measurement set. */
        let (mut ppp, o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e9);
        ppp.opt.snrmask.ena[0] = true;
        ppp.opt.snrmask.mask[0] = [46.0; 9];
        let (nv, _v, _exc) = run_one_sat_prefit(&mut ppp, &o, &rs, &vel, &dts, &var_rs);
        assert_eq!(nv, 0, "45.6 dB-Hz is below the configured 46 dB-Hz mask");
    }

    #[test]
    fn ppp_res_iflc_commits_pair_observation_code() {
        /* fidelity: ppp_res #640 — an iono-free row records slot 0's code and
        the code of the actually paired slot, so outsolstat can print 2I+6I. */
        let (mut ppp, o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e9);
        ppp.opt.ionoopt = IONOOPT_IFLC;
        let (nv, _v, exc) = run_one_sat_prefit(&mut ppp, &o, &rs, &vel, &dts, &var_rs);
        assert_eq!(nv, 2, "IFLC forms one phase row and one code row");
        assert!(!exc[0]);
        let ssat = ppp.ssat[0];
        assert_eq!(ssat.vsat, [1, 0]);
        assert_eq!(
            ssat.code[..2],
            [
                mrtk_io::sigplan::obs2code("1C"),
                mrtk_io::sigplan::obs2code("2W")
            ]
        );
    }

    #[test]
    fn ppp_res_keeps_rejected_residuals_and_counts_upstream_rejc_kind() {
        let (mut high, oh, rsh, velh, dtsh, var_rsh) = one_sat_residual_fixture(1e9);
        let (nv_high, vhigh, _) = run_one_sat_prefit(&mut high, &oh, &rsh, &velh, &dtsh, &var_rsh);
        assert_eq!(nv_high, 4);

        let (mut ppp, o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e-9);
        let (nv, _v, exc) = run_one_sat_prefit(&mut ppp, &o, &rs, &vel, &dts, &var_rs);
        assert_eq!(nv, 0);
        assert!(exc[0]);
        let ssat = ppp.ssat[0];
        assert_eq!(ssat.resc[0], vhigh[0]);
        assert_eq!(ssat.resp[0], vhigh[1]);
        assert_eq!(ssat.resc[1], vhigh[2]);
        assert_eq!(ssat.resp[1], vhigh[3]);
        assert_eq!(ssat.vsat, [0, 0]);
        assert!(ssat.code.iter().all(|&c| c == 0));
        assert_eq!(ssat.rejc, [2, 2]);
    }

    #[test]
    fn ppp_res_postfit_reject_counts_code_measurement_kind() {
        let (mut ppp, mut o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e9);
        // Measure the fixture residuals once, then cancel both phase rows by
        // cycle count while leaving the two pseudorange residuals at metres
        // scale. The larger L2-code row is then the postfit outlier, so
        // upstream kind indexing must increment rejc[1] (code), not the
        // per-frequency slot alone.
        let (nv_seed, v_seed, _) = run_one_sat_prefit(&mut ppp, &o, &rs, &vel, &dts, &var_rs);
        assert_eq!(nv_seed, 4);
        o.l[0] -= v_seed[0] * FREQ1 / CLIGHT;
        o.l[1] -= v_seed[2] * mrtk_nav::has::FREQ2 / CLIGHT;
        let obs = [&o];
        let x = ppp.x.clone();
        let mut exc = [false];
        let (nv, v, _h, _r, _rr) = ppp_res(
            &mut ppp, false, &obs, &rs, &vel, &dts, &var_rs, &x, &[0.0; 3], &mut exc, None, None,
        );
        assert_eq!(nv, 0);
        assert!(v.is_empty());
        assert!(exc[0]);
        assert_eq!(ppp.ssat[0].rejc, [0, 1]);
    }

    #[test]
    fn update_ssat_status_writes_snr_and_latches_epoch_slip() {
        let (mut ppp, o, _rs, _vel, _dts, _var_rs) = one_sat_residual_fixture(1e9);
        ppp.ssat[0].vsat = [1, 0];
        ppp.ssat[0].lock = [4, 8];
        ppp.ssat[0].outc = [7, 9];
        ppp.ssat[0].slip = [1, 2];
        ppp.ssat[0].slipc = [3, 4];
        let obs = [&o];
        update_ssat_status(&mut ppp, &obs);
        let ssat = ppp.ssat[0];
        assert_eq!(ssat.lock, [5, 8]);
        assert_eq!(ssat.outc, [0, 9]);
        assert_eq!(ssat.snr, [45600, 34500]);
        assert_eq!(ssat.slipc, [4, 5]);
    }

    fn doppler_oracle_fixture(thresdop: f64) -> (Ppp, Obs, Obs) {
        /* oracle: /tmp/pppdopprobe.c embedding upstream mrtk_ppp.c (probe not
        committed). sat7 clean at 4500 cyc/s over tt=30s with D=-4500Hz; sat8
        identical plus a +5 cycle jump on f0 only. upstream answers:
        thresdop=0.05 → slip7=0,0 slip8=1,0; thresdop=0 → no slips; no phase
        memory → no slips. */
        let t0 = Gtime {
            sec: 1_564_128_000,
            frac: 0.0,
        };
        let t1 = t0.timeadd(30.0);
        let mut o7 = Obs::default();
        o7.time = t1;
        o7.sat = 7;
        let mut o8 = Obs::default();
        o8.time = t1;
        o8.sat = 8;
        let phase = 1_000_000.0 + 4500.0 * 30.0;
        for f in 0..2 {
            o7.l[f] = phase;
            o7.d[f] = -4500.0;
            o8.l[f] = phase;
            o8.d[f] = -4500.0;
        }
        o8.l[0] += 5.0;
        let opt = PppOptions {
            thresdop,
            ..PppOptions::default()
        };
        let mut ppp = Ppp::new(opt);
        for sat in [7usize, 8] {
            for f in 0..NFREQ {
                ppp.ssat[sat - 1].pt[f] = t0;
                ppp.ssat[sat - 1].ph[f] = 1_000_000.0;
            }
        }
        (ppp, o7, o8)
    }

    #[test]
    fn detslp_dop_marks_upstream_oracle_slip_pattern() {
        let (mut ppp, o7, o8) = doppler_oracle_fixture(0.05);
        let obs = [&o7, &o8];
        detslp_dop(&mut ppp, &obs);
        assert_eq!(ppp.ssat[6].slip, [0, 0]);
        assert_eq!(ppp.ssat[7].slip, [1, 0]);
    }

    #[test]
    fn detslp_dop_gate_off_and_no_memory_produce_no_slips() {
        let (mut off, o7, o8) = doppler_oracle_fixture(0.0);
        let obs = [&o7, &o8];
        detslp_dop(&mut off, &obs);
        assert_eq!(off.ssat[6].slip, [0, 0]);
        assert_eq!(off.ssat[7].slip, [0, 0]);

        let (mut nomem, o7, o8) = doppler_oracle_fixture(0.05);
        for sat in 0..MAXSAT {
            nomem.ssat[sat].ph = [0.0; NFREQ];
        }
        let obs = [&o7, &o8];
        detslp_dop(&mut nomem, &obs);
        assert_eq!(nomem.ssat[6].slip, [0, 0]);
        assert_eq!(nomem.ssat[7].slip, [0, 0]);
    }

    #[test]
    fn update_ssat_status_updates_doppler_phase_memory() {
        let (mut ppp, o7, _o8) = doppler_oracle_fixture(0.05);
        let before = ppp.ssat[6].pt[0];
        assert_ne!(o7.time.timediff(&before), 0.0);
        let obs = [&o7];
        update_ssat_status(&mut ppp, &obs);
        assert_eq!(ppp.ssat[6].pt[0].timediff(&o7.time), 0.0);
        assert_eq!(ppp.ssat[6].ph[0], o7.l[0]);
        assert_eq!(ppp.ssat[6].ph[1], o7.l[1]);

        /* upstream update_stat skips zero-phase rows: memory must not move */
        let mut oz = o7;
        oz.l = [0.0; mrtk_io::rinex_obs::NOBSSLOT];
        let tzero = oz.time.timeadd(30.0);
        oz.time = tzero;
        let obs = [&oz];
        update_ssat_status(&mut ppp, &obs);
        assert_eq!(ppp.ssat[6].pt[0].timediff(&o7.time), 0.0);
        assert_eq!(ppp.ssat[6].ph[0], o7.l[0]);
    }

    #[test]
    fn ppp_res_clears_code_but_not_residual_memory_when_rows_disappear() {
        let (mut ppp, o, rs, vel, dts, var_rs) = one_sat_residual_fixture(1e9);
        let (nv, v, _) = run_one_sat_prefit(&mut ppp, &o, &rs, &vel, &dts, &var_rs);
        assert_eq!(nv, 4);
        let resc0 = v[0];
        let resp0 = v[1];
        assert_ne!(ppp.ssat[0].code[0], 0);

        let mut empty = o;
        empty.l = [0.0; mrtk_io::rinex_obs::NOBSSLOT];
        empty.p = [0.0; mrtk_io::rinex_obs::NOBSSLOT];
        let (nv_empty, _v, _) = run_one_sat_prefit(&mut ppp, &empty, &rs, &vel, &dts, &var_rs);
        assert_eq!(nv_empty, 0);
        assert!(ppp.ssat[0].code.iter().all(|&c| c == 0));
        assert_eq!(ppp.ssat[0].resc[0], resc0);
        assert_eq!(ppp.ssat[0].resp[0], resp0);
    }
}
