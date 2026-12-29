//! zero-differenced corrected-measurement assembly for PPP-RTK.
//!
//! fidelity: mrtklib src/clas/mrtk_clas_osr.c clas_osr_zdres, restricted to
//! the validated single-channel CSSR lane. This module owns the reusable
//! production assembly shared by realtime rtksvr and post-processing probes:
//! correction-grid interpolation, SSR-corrected satellite geometry, signal
//! pair selection, phase windup, antenna correction, displacement compensation
//! and residual formation. Persistent pieces that upstream keeps in
//! `clas_osr_ctx_t` live in [`MeasAssembler`].

use mrtk_clas::compdisp::{compensatedisp, compensatedisp_meas, compensatedisp_sig, CompState};
use mrtk_clas::corr::ClasCorr;
use mrtk_clas::corrmeas::{corrmeas_assemble, GridCtx, SsrSatState};
use mrtk_clas::gridsel::ClasGrid;
use mrtk_clas::interp::{get_sttv, trop_data_ratio, StecSeries};
use mrtk_clas::isb::IsbTable;
use mrtk_clas::oload::ClasOload;
use mrtk_clas::satcorr::{update_sis_state, SisSample, SisState};
use mrtk_clas::zdres::phase_windup_clas;
use mrtk_clas::zdres::{
    adjust_epoch_hop_flag, assemble_corrections, model_rows, prectrop_apply, shapiro, CorrMeas,
};
use mrtk_core::coord::{ecef2pos, geodist, satazel};
use mrtk_core::time::{epoch2time, time2epoch, Gtime};
use mrtk_io::sigplan::{code2freq, code2freq_num, freq_idx2freq_num, sat_lambda, SigPlan};
use mrtk_models::antenna::{antmodel, Pcv};
use mrtk_models::geoid::geoidh;
use mrtk_models::tides::{enu2ecef_geocentric, tide_oload, tidedisp_erp};
use mrtk_nav::satpos::NavSys;
use mrtk_nav::{eph::Eph, ephclk::ephclk_with, satpos::satpos_eph, Nav};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::ddres::DdresObs;
use crate::detslp::SlipObs;

pub const CLIGHT: f64 = 299_792_458.0;
const NF: usize = 5;
const CSSR_INVALID: f64 = -10000.0;
const MAXSAT: usize = 231;

type StecGridBuild = (
    Vec<StecSeries>,
    Vec<usize>,
    Vec<f64>,
    Option<Vec<Vec<f64>>>,
    Option<Vec<f64>>,
);
pub type BiasObs = Vec<Vec<(i32, f64, f64, f64)>>;

fn pbias_slip_repair(prev_key: f64, key: f64, lam: f64, dt_pbias: f64) -> f64 {
    if lam <= 0.0 || dt_pbias == 0.0 || dt_pbias.abs() >= 120.0 {
        return 0.0;
    }
    let dcpc = key - prev_key;
    if dcpc >= 95.0 * lam && dcpc < 105.0 * lam {
        -100.0
    } else if dcpc <= -95.0 * lam && dcpc > -105.0 * lam {
        100.0
    } else {
        0.0
    }
}

fn navsys_code(sys: NavSys) -> i32 {
    match sys {
        NavSys::Gps => 0x01,
        NavSys::Glo => 0x04,
        NavSys::Gal => 0x08,
        NavSys::Qzs => 0x10,
        NavSys::Cmp => 0x20,
        NavSys::Sbs => 0x40,
        _ => 0,
    }
}

/// realtime/post observation representation consumed by the assembler. The
/// arrays use the receiver decoder's semantic signal-plan slots.
#[derive(Clone, Copy)]
pub struct MeasObs {
    pub time: Gtime,
    pub sat: i32,
    pub code: [u8; 10],
    pub l: [f64; 10],
    pub p: [f64; 10],
    /// C/N0 in dB-Hz per semantic signal-plan slot; zero means unknown.
    pub snr: [f64; 10],
    pub lli: [u8; 10],
}

impl Default for MeasObs {
    fn default() -> Self {
        Self {
            time: Gtime::default(),
            sat: 0,
            code: [0; 10],
            l: [0.0; 10],
            p: [0.0; 10],
            snr: [0.0; 10],
            lli: [0; 10],
        }
    }
}

/// Convert one post-processing RINEX/BINEX observation row into the semantic
/// CLAS measurement-slot layout. Rust input rows carry packed two-byte RINEX
/// code suffixes in their physical slots; PPP-RTK assembly consumes canonical
/// obs codes keyed by frequency number (L1/E1 -> slot0, L2 -> slot1,
/// L5/E5a/E5Q -> slot2), matching the upstream CLAS engine layout.
pub fn meas_obs_from_rinex(o: &mrtk_io::rinex_obs::Obs) -> MeasObs {
    let mut out = MeasObs {
        time: o.time,
        sat: o.sat,
        ..Default::default()
    };
    for slot in 0..mrtk_io::sig::NFREQ {
        let packed = o.code[slot];
        if packed == 0 {
            continue;
        }
        let label = [(packed >> 8) as u8 as char, (packed & 0xff) as u8 as char]
            .iter()
            .collect::<String>();
        let code = mrtk_io::sigplan::obs2code(label.trim());
        if code == 0 {
            continue;
        }
        let dst = match mrtk_io::sigplan::code2freq_num(code) {
            1 => 0usize,
            2 => 1,
            5 => 2,
            _ => continue,
        };
        out.code[dst] = code;
        out.l[dst] = o.l[slot];
        out.p[dst] = o.p[slot];
        out.snr[dst] = o.snr[slot];
        out.lli[dst] = o.lli[slot];
    }
    out
}

/// inputs needed to re-evaluate upstream compensatedisp during nonlinear
/// reassembly. Correction terms other than compL remain first-pass owned by
/// `ReasmSat`; compL is the term whose gate depends on the pbreset flags set
/// by ddres after the first zdres pass.
#[derive(Clone)]
pub struct CompReasmInput {
    /// upstream posopt[5]: 1 CSSR rate compensation, 2 measurement GF lane
    pub mode: i32,
    pub stec_data_time: Option<f64>,
    /// carrier measurements in cycles as passed to the meas-mode lane
    pub carrier: [f64; NF],
    pub iono: f64,
    pub pbias: [f64; NF],
    /// first NF CSSR signal-mode entries used by obsfreqs slot mapping
    pub smode: [i32; NF],
}

/// persistent upstream `prtk_ctx.cpc/pt0` phase-bias continuity state for
/// one correction channel. Reassembly recomputes the key after pass-dependent
/// correction terms (notably compL) change, so the state is shared with each
/// captured satellite lane rather than being writable only during first-pass
/// assembly.
#[derive(Clone)]
pub struct PbiasCont {
    pub cpc: [[f64; MAXSAT]; NF],
    pub pt0: [f64; MAXSAT],
}

impl Default for PbiasCont {
    fn default() -> Self {
        Self {
            cpc: [[0.0; MAXSAT]; NF],
            pt0: [0.0; MAXSAT],
        }
    }
}

/// per-satellite geometric state captured during first-pass assembly. The
/// upstream SND pass rebuilds residuals from these terms after the filter
/// position update.
#[derive(Clone)]
pub struct ReasmSat {
    pub sat: i32,
    pub sys: i32,
    /// upstream opt.nf compact residual row count basis
    pub nf: usize,
    pub rs: [f64; 6],
    pub dts: f64,
    pub prc: [f64; NF],
    pub cpc: [f64; NF],
    /// corrected phase/code observation pairs after ISB and frequency pairing
    pub cp_pr: [(f64, f64); NF],
    pub lam: Vec<f64>,
    /// compL values already baked into `cpc` during the first pass
    pub comp: [f64; NF],
    pub comp_input: Option<CompReasmInput>,
    /// shared persistent compensatedisp state. upstream zdres recomputation
    /// mutates this context when pbreset zeroes the displacement coefficient.
    pub compst: Option<Arc<Mutex<CompState>>>,
    /// channel-owned upstream cpc/pt0 continuity state shared with the assembler
    pub pbias_cont: Option<Arc<Mutex<PbiasCont>>>,
    /// phase-bias generation timestamp (`ssr.t0[5]`) as GPS seconds
    pub pbias_time: f64,
    /// orbit/clock correction detection pair captured in the first pass
    pub pbias_orb_clk: (f64, f64),
    /// frequency slots whose phase/code biases were valid for continuity tracking
    pub pbias_valid: [bool; NF],
    /// upstream nav.filreset suppression active for this epoch
    pub pbias_suppress: bool,
    /// zdres-recorded raw receiver observation code per frequency slot
    pub code: Vec<u8>,
}

/// one generated VRS satellite observation. Arrays use the upstream
/// NFREQ+NEXOBS=10 observation width; only the first `ns` compressed CSSR
/// signal slots are meaningful in this lane.
#[derive(Clone)]
pub struct VrsSatMeas {
    pub sat: i32,
    pub sys: i32,
    pub ns: usize,
    pub code: [u8; 10],
    pub lam: [f64; 10],
    pub p: [f64; 10],
    pub c: [f64; 10],
    pub pbias_ofst: [f64; 10],
    pub pbias: [f64; 10],
    pub cbias: [f64; 10],
    pub trop: f64,
    pub iono: f64,
    pub cpc_corr: [f64; 10],
    pub prc_corr: [f64; 10],
    pub sis: f64,
    pub azel: [f64; 2],
}

pub struct VrsEpoch {
    pub sats: Vec<VrsSatMeas>,
    pub rr_geo: [f64; 3],
    pub tide_disp: [f64; 3],
    pub time_gps_s: f64,
}

/// upstream tidal-correction inputs for one epoch. `mode` keeps the CLAS
/// semantic values: 1 solid, 2 solid+station OTL+pole,
/// 3 solid+CLAS-grid OTL+pole.
#[derive(Default)]
pub struct TideCfg<'a> {
    pub mode: i32,
    pub station_odisp: Option<&'a [f64]>,
    pub oloads: Option<&'a [ClasOload]>,
    /// upstream nav->erp input to tidedisp. Positioning callers pass the
    /// embedded object even when no ERP rows were read; an empty table still
    /// enables the pole-tide branch with zero-filled erpv.
    pub erp: Option<&'a mrtk_io::erp::Erp>,
}

pub struct MeasEpoch {
    pub obs: Vec<DdresObs>,
    /// (sat, cp, pr, wavelength) per frequency slot for `udbias`
    pub bias_obs: Vec<Vec<(i32, f64, f64, f64)>>,
    pub slip_obs: Vec<SlipObs>,
    pub tropmapf_base: Vec<f64>,
    pub reasm: Vec<ReasmSat>,
    /// geometric receiver position after the epoch solid/pole tide displacement
    pub rr_geo: [f64; 3],
    /// tide displacement actually applied to the receiver position
    pub tide_disp: [f64; 3],
    pub time_gps_s: f64,
}

/// persistent zero-difference assembly state.
pub struct MeasAssembler {
    compst: [Arc<Mutex<CompState>>; 2],
    phw: [f64; MAXSAT],
    sis: [[SisState; MAXSAT]; 2],
    /// upstream prtk_ctx.cpc/pt0 phase-bias continuity history. Keys are
    /// semantic frequency slots and internal satellite indexes; values are
    /// `orbit-clock+CPC` in metres. The Arc is copied into reassembly lanes so
    /// postfit zdres can commit the recomputed key as upstream does.
    pbias_cont: [Arc<Mutex<PbiasCont>>; 2],
    /// upstream osr_ctx.pbias_ofst in the VRS/output lane (cycles), channel-local
    pbias_ofst: [[f64; MAXSAT * NF]; 2],
    /// rover SNR mask copied from prcopt at epoch assembly. Rust ownership
    /// adaptation: upstream passes opt through zdres; the stateful assembler
    /// owns this run-static configuration beside its correction continuity.
    pub snrmask: mrtk_core::misc::SnrMask,
    /// receiver-dependent L2C quarter-cycle shift in cycles. This is the
    /// run-static result of upstream phasshft=table plus nav->sfts lookup.
    pub l2c_shift_cycles: f64,
    last_facility: [i32; 2],
    pbias_suppress: [bool; 2],
}

fn lock_compst(compst: &Arc<Mutex<CompState>>) -> MutexGuard<'_, CompState> {
    compst.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_pbias_cont(cont: &Arc<Mutex<PbiasCont>>) -> MutexGuard<'_, PbiasCont> {
    cont.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for MeasAssembler {
    fn default() -> Self {
        Self {
            compst: std::array::from_fn(|_| Arc::new(Mutex::new(CompState::default()))),
            phw: [0.0; MAXSAT],
            sis: std::array::from_fn(|_| std::array::from_fn(|_| SisState::default())),
            pbias_cont: std::array::from_fn(|_| Arc::new(Mutex::new(PbiasCont::default()))),
            pbias_ofst: [[0.0; MAXSAT * NF]; 2],
            snrmask: mrtk_core::misc::SnrMask::default(),
            l2c_shift_cycles: 0.0,
            last_facility: [-1; 2],
            pbias_suppress: [false; 2],
        }
    }
}

fn doy(time: Gtime) -> f64 {
    let ep = time2epoch(time);
    let jan1 = epoch2time(&[ep[0], 1.0, 1.0, 0.0, 0.0, 0.0]);
    (time.sec - jan1.sec) as f64 / 86400.0 + 1.0
}

fn apply_l2c_shift(l3: &mut [f64; NF], codes: &[i32; NF], shift_cycles: f64) {
    if NF > 1
        && codes[1] >= 0
        && codes[1] <= u8::MAX as i32
        && mrtk_clas::isb::is_l2c(codes[1] as u8)
    {
        l3[1] += shift_cycles;
    }
}

pub(crate) fn pairmask_from_slots(
    sysc: u32,
    posopt: &[i32; 13],
    slot1_phase: bool,
    slot1_code: bool,
    slot2_phase: bool,
    slot2_code: bool,
) -> u32 {
    // fidelity: clas_osr_selfreqpair. The returned bits are secondary slots:
    // bit0 selects slot1 and bit1 selects slot2. Galileo prefers E5a in slot2;
    // GPS/QZSS follow posopt[10]/posopt[12], with auto defaulting to L1+L2.
    const SYS_GPS: u32 = 0x01;
    const SYS_GAL: u32 = 0x08;
    const SYS_QZS: u32 = 0x10;
    if sysc & SYS_GAL != 0 {
        return if slot2_phase || slot2_code { 2 } else { 0 };
    }
    let optf = if sysc & SYS_GPS != 0 {
        posopt[10]
    } else if sysc & SYS_QZS != 0 {
        posopt[12]
    } else {
        0
    };
    const POSL1: i32 = 1;
    const POSL1L2: i32 = 2;
    const POSL1L5: i32 = 3;
    const POSL1L2L5: i32 = 4;
    const POSL1L5_L2: i32 = 5;
    if optf == POSL1 {
        return 0;
    }
    if optf == POSL1L2L5 {
        return 1 + 2;
    }
    if optf == POSL1L5 {
        return 2;
    }
    if optf == POSL1L5_L2 && slot2_phase && slot2_code {
        return 2;
    }
    if optf == POSL1L2 {
        return if slot1_phase || slot1_code { 1 } else { 0 };
    }
    1
}

fn pairmask(sys: NavSys, posopt: &[i32; 13], obs: &MeasObs) -> u32 {
    pairmask_from_slots(
        navsys_code(sys) as u32,
        posopt,
        obs.l.get(1).copied().unwrap_or(0.0) != 0.0,
        obs.p.get(1).copied().unwrap_or(0.0) != 0.0,
        obs.l.get(2).copied().unwrap_or(0.0) != 0.0,
        obs.p.get(2).copied().unwrap_or(0.0) != 0.0,
    )
}

fn build_stec_grid(corr: &ClasCorr, grid: &ClasGrid) -> Option<StecGridBuild> {
    let n = grid.num;
    if n == 0 || n > 4 {
        return None;
    }
    let mut series = Vec::with_capacity(n);
    let mut index = Vec::with_capacity(n);
    let mut weight = Vec::with_capacity(n);
    for k in 0..n {
        let gp = *grid.index.get(k)?;
        let sg = corr.stec.get(gp)?;
        series.push(StecSeries {
            data: sg
                .data
                .iter()
                .map(|d| mrtk_clas::interp::StecEntry {
                    sat: d.sat as i32,
                    time_gps_s: d.time_gps_s,
                    iono: d.iono as f64,
                    rate: d.rate as f64,
                    rms: d.rms as f64,
                    quality: d.quality as f64,
                    slip: d.slip as i32,
                })
                .collect(),
        });
        index.push(k);
        weight.push(grid.weight[k]);
    }
    let gmat = if n == 4 {
        Some(grid.gmat.iter().map(|r| r.to_vec()).collect::<Vec<_>>())
    } else {
        None
    };
    let emat = if n == 4 {
        Some(grid.emat.to_vec())
    } else {
        None
    };
    Some((series, index, weight, gmat, emat))
}

/// troposphere interpolation over the selected correction grid. The returned
/// ratio is converted back to metres by [`prectrop_apply`].
fn trop_grid_ratio(corr: &ClasCorr, grid: &ClasGrid, time: f64) -> Option<(f64, f64)> {
    let n = grid.num;
    if n == 0 || n > 4 {
        return None;
    }
    let mut ztdr = [0.0; 4];
    let mut zwdr = [0.0; 4];
    let mut valid = [false; 4];
    let mut valid_n = 0usize;
    for (k, v) in valid.iter_mut().enumerate().take(n) {
        let gi = grid.index[k];
        let z = corr.zwd.get(gi)?.data?;
        if !matches!(z.valid, 1 | 2) {
            continue;
        }
        let pos = corr.zwd[gi].pos;
        let lat = (pos[0] as f64).to_radians();
        let _hs_grid = pos[2] as f64;
        let hg = geoidh(&[lat, (pos[1] as f64).to_radians()]);
        let (tdvd, twvd) = get_sttv(
            doy(Gtime {
                sec: time.floor() as i64,
                frac: time.fract(),
            }),
            lat,
            0.0,
            hg,
        )?;
        let tt = time - z.time_gps_s;
        if let Some((ztd, zwd)) = trop_data_ratio(z.ztd, z.zwd, tt, tdvd, twvd) {
            ztdr[k] = ztd;
            zwdr[k] = zwd;
            *v = true;
            valid_n += 1;
        }
    }
    if valid_n == 0 {
        return None;
    }
    let (mut ztd, mut zwd) = (0.0, 0.0);
    if n == 4 && valid_n == 4 {
        let mut ztds = [0.0; 4];
        let mut zwds = [0.0; 4];
        for i in 0..4 {
            for j in 0..4 {
                ztds[i] += grid.gmat[i][j] * ztdr[j];
                zwds[i] += grid.gmat[i][j] * zwdr[j];
            }
        }
        for i in 0..4 {
            ztd += grid.emat[i] * ztds[i];
            zwd += grid.emat[i] * zwds[i];
        }
    } else {
        let mut wsum = 0.0;
        for k in 0..n {
            if !valid[k] {
                continue;
            }
            ztd += ztdr[k] * grid.weight[k];
            zwd += zwdr[k] * grid.weight[k];
            wsum += grid.weight[k];
        }
        if wsum == 0.0 {
            return None;
        }
        ztd /= wsum;
        zwd /= wsum;
    }
    Some((ztd, zwd))
}

fn isb_bias(table: Option<&IsbTable>, sys: NavSys, freq_num: i32, typ: char) -> f64 {
    let Some(table) = table else { return 0.0 };
    let ch = match sys {
        NavSys::Gps => 'G',
        NavSys::Qzs => 'J',
        NavSys::Gal => 'E',
        NavSys::Glo => 'R',
        NavSys::Cmp => 'C',
        _ => ' ',
    };
    if ch == ' ' || freq_num <= 0 || freq_num > u8::MAX as i32 {
        0.0
    } else {
        table.bias(ch, freq_num as u8, typ)
    }
}

/// fidelity: ocean_tide_clasgrid — evaluate BLQ harmonics at the selected
/// gridpoints, bilinearly interpolate for four-point cells and otherwise use
/// the upstream grid-weight weighted average, then rotate ENU displacement to ECEF.
pub fn ocean_tide_clasgrid(
    time: Gtime,
    rr: &[f64; 3],
    grid: &ClasGrid,
    oloads: Option<&[ClasOload]>,
) -> Option<[f64; 3]> {
    let oloads = oloads?;
    if grid.network <= 0 || grid.num == 0 || grid.num > 4 {
        return None;
    }
    let oload = oloads.get((grid.network - 1) as usize)?;
    if oload.gridnum == 0 {
        return None;
    }
    let tutc = time.gpst2utc();
    let mut denu_grid = [[0.0; 3]; 4];
    for (i, denu) in denu_grid.iter_mut().enumerate().take(grid.num) {
        let idx = grid.index[i];
        let odisp = oload.odisp.get(idx)?;
        *denu = tide_oload(tutc, odisp);
    }
    let mut denu = [0.0; 3];
    if grid.num == 4 {
        for comp in 0..3 {
            let mut val = [0.0; 4];
            let mut vali = [0.0; 4];
            for j in 0..4 {
                val[j] = denu_grid[j][comp];
            }
            for i in 0..4 {
                for j in 0..4 {
                    vali[i] += grid.gmat[i][j] * val[j];
                }
            }
            for i in 0..4 {
                denu[comp] += grid.emat[i] * vali[i];
            }
        }
    } else {
        for i in 0..grid.num.min(4) {
            for comp in 0..3 {
                denu[comp] += denu_grid[i][comp] * grid.weight[i];
            }
        }
    }
    Some(enu2ecef_geocentric(rr, &denu))
}

fn tow_from_abs(t: f64) -> f64 {
    let sec = t.floor() as i64;
    Gtime {
        sec,
        frac: t - sec as f64,
    }
    .tow()
}

/// fidelity: ephpos finite-difference velocity/clock drift lane — forward
/// 1 ms step (`tt=1E-3`).
fn ephpos6(time: Gtime, eph: &Eph) -> Option<([f64; 6], [f64; 2])> {
    let sp0 = satpos_eph(time, eph);
    if sp0.rs.iter().all(|v| *v == 0.0) {
        return None;
    }
    let dt = 0.001;
    let sp1 = satpos_eph(time.timeadd(dt), eph);
    let mut rs6 = [0.0; 6];
    rs6[..3].copy_from_slice(&sp0.rs);
    for c in 0..3 {
        rs6[3 + c] = (sp1.rs[c] - sp0.rs[c]) / dt;
    }
    // fidelity: satpos_ssr does not reuse the analytic broadcast relativistic
    // clock term. It recomputes the clock from the ephemeris polynomial and the
    // finite-difference velocity as -2·dot(r,v)/c² before adding the SSR clock.
    // The analytic and finite-difference forms differ by centimetres of range,
    // enough to move CLAS float ambiguities and PAR ratios.
    let tk = time.timediff(&eph.toc);
    let mut dts = eph.f0 + eph.f1 * tk + eph.f2 * tk * tk;
    dts -= 2.0 * (rs6[0] * rs6[3] + rs6[1] * rs6[4] + rs6[2] * rs6[5]) / (CLIGHT * CLIGHT);
    let drift = eph.f1 + 2.0 * eph.f2 * tk;
    Some((rs6, [dts, drift]))
}

fn rac_frame(rs6: &[f64; 6]) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    let vel = [rs6[3], rs6[4], rs6[5]];
    let vn = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
    if vn == 0.0 {
        return None;
    }
    let ea = [vel[0] / vn, vel[1] / vn, vel[2] / vn];
    let rcross = [
        rs6[1] * vel[2] - rs6[2] * vel[1],
        rs6[2] * vel[0] - rs6[0] * vel[2],
        rs6[0] * vel[1] - rs6[1] * vel[0],
    ];
    let rn = (rcross[0] * rcross[0] + rcross[1] * rcross[1] + rcross[2] * rcross[2]).sqrt();
    if rn == 0.0 {
        return None;
    }
    let ec = [rcross[0] / rn, rcross[1] / rn, rcross[2] / rn];
    let er = [
        ea[1] * ec[2] - ea[2] * ec[1],
        ea[2] * ec[0] - ea[0] * ec[2],
        ea[0] * ec[1] - ea[1] * ec[0],
    ];
    Some((er, ea, ec))
}

/// fidelity: clas_osr_adjust_r_dts — recompute the geometric range/clock with
/// the previous-IODE broadcast ephemeris when the SSR boundary also changed
/// IODE. The initial transmission-time estimate is iterated once through the
/// broadcast clock, exactly as upstream.
fn adjust_r_dts(
    time: Gtime,
    sat: i32,
    corr: &ClasCorr,
    nav: &Nav,
    rr: &[f64; 3],
    pr0: f64,
    previode: i32,
) -> Option<(f64, f64)> {
    let isat = (sat - 1) as usize;
    let mut dts_time = time.timeadd(-pr0 / CLIGHT);
    if let Some(eph0) = nav.seleph(dts_time, sat, previode) {
        if let Some(dt) = ephclk_with(dts_time, eph0) {
            dts_time = dts_time.timeadd(-dt);
        }
    }
    // fidelity: ephpos selects by teph (the observation epoch), then evaluates
    // that ephemeris at the iterated transmission time.
    let eph = nav.seleph(time, sat, previode)?;
    let (mut rs6, _) = ephpos6(dts_time, eph)?;
    // fidelity: upstream adjust_r_dts calls plain ephpos(), not the SSR clock
    // branch of satpos_ssr(). Its returned clock is therefore eph2pos()'s
    // analytic relativistic broadcast clock, not the finite-difference
    // -2·dot(r,v)/c² recomputation used for the current-IODE SSR geometry.
    let dts = satpos_eph(dts_time, eph).dts;
    let (er, ea, ec) = rac_frame(&rs6)?;
    let deph = [corr.deph0[isat], corr.deph1[isat], corr.deph2[isat]];
    for c in 0..3 {
        rs6[c] += -(er[c] * deph[0] + ea[c] * deph[1] + ec[c] * deph[2]);
    }
    let rs3 = [rs6[0], rs6[1], rs6[2]];
    let (r, _) = geodist(&rs3, rr);
    Some((r, dts + corr.c0[isat] / CLIGHT))
}

/// fidelity: mrtk_clas_osr.c tidecorr switch translation. Nonzero values
/// other than 2/3 deliberately fall through to solid-only, including mode 1.
fn tideopt_mask(mode: i32) -> i32 {
    if mode == 2 {
        7
    } else if mode == 3 {
        5
    } else {
        1
    }
}

fn osr_l1idx(
    smode: &[i32],
    ns: usize,
    sysc: u32,
    rnxopt: &str,
    plan: Option<&SigPlan>,
) -> Option<usize> {
    let mut best = None;
    let mut bestpri = -1;
    for (i, &mode) in smode.iter().take(ns).enumerate() {
        if mode <= 0 || mode > u8::MAX as i32 {
            continue;
        }
        if mrtk_clas::osrutil::code_freq_idx(sysc as i32, mode) != 1 {
            continue;
        }
        let code = mode as u8;
        let pri = if sysc == 0x10 {
            if let Some(pos) = rnxopt.find("-JL1") {
                // fidelity: upstream osr_l1_pri gives an explicitly selected
                // QZSS L1 signal priority 15 and suppresses every other L1.
                let obs = mrtk_io::sigplan::code2obs(code);
                if rnxopt.as_bytes().get(pos + 4) == obs.as_bytes().get(1) {
                    15
                } else {
                    0
                }
            } else {
                // fidelity: claslib QZSS L1 priority C>S>L>X>Z.
                [1u8, 7, 8, 12, 13]
                    .iter()
                    .position(|&c| c == code)
                    .map(|ix| 14 - ix as i32)
                    .unwrap_or(0)
            }
        } else {
            mrtk_io::sigplan::getcodepri(sysc, code, rnxopt, plan)
        };
        if pri > bestpri {
            bestpri = pri;
            best = Some(i);
        }
    }
    best
}

/// fidelity: clas_osr_vrs_codes — compressed CSSR signal order, with duplicate
/// L1 output suppressed to the selected L1 signal when SSR ionosphere
/// compensation is active.
pub fn osr_vrs_codes(
    corr: &ClasCorr,
    isat: usize,
    sysc: u32,
    posopt: &[i32; 13],
    rnxopt: &str,
    plan: Option<&SigPlan>,
) -> ([u8; 10], usize, Option<usize>) {
    let smode = &corr.smode[isat];
    let ns = smode.iter().filter(|&&m| m != 0).count().min(5);
    let l1 = if posopt[5] == 1 {
        osr_l1idx(smode, ns, sysc, rnxopt, plan)
    } else {
        None
    };
    let mut codes = [0u8; 10];
    for j in 0..ns {
        let mode = smode[j];
        if mode <= 0 || mode > u8::MAX as i32 {
            continue;
        }
        if let Some(l1i) = l1 {
            if j != l1i && mrtk_clas::osrutil::code_freq_idx(sysc as i32, mode) == 1 {
                continue;
            }
        }
        codes[j] = mode as u8;
    }
    (codes, ns, l1)
}

impl MeasAssembler {
    /// raw observation inputs for the upstream udstate_ppp lane. Unlike the
    /// corrected-measurement assembler this deliberately does not apply ISB or
    /// correction-validity gates: upstream udbias/detslp run before correction
    /// retrieval on the receiver observations themselves.
    pub fn udstate_obs(obs: &[MeasObs], plan: &SigPlan) -> (BiasObs, Vec<SlipObs>, Vec<DdresObs>) {
        let mut bias = vec![Vec::new(); NF];
        let mut slips = Vec::new();
        let mut sats = Vec::new();
        for o in obs {
            let Some((sys_enum, _)) = mrtk_io::sig::satno2sysprn(o.sat) else {
                continue;
            };
            let sysc = navsys_code(sys_enum) as u32;
            let mut lam = [0.0; NF];
            for (f, lami) in lam.iter_mut().enumerate() {
                *lami = sat_lambda(sysc, f, ' ', 0, Some(plan));
                bias[f].push((o.sat, o.l[f], o.p[f], *lami));
            }
            slips.push(SlipObs {
                sat: o.sat,
                l: o.l.to_vec(),
                lli: o.lli.to_vec(),
                lam: lam.to_vec(),
            });
            // udion/udbias need the raw satellite list before corrected
            // measurement assembly exists. Geometric fields stay zero: this
            // vector is consumed only by the time-update half of the epoch.
            sats.push(DdresObs {
                sat: o.sat,
                sys: sysc as i32,
                y: vec![0.0; NF * 2],
                e: [0.0; 3],
                azel: [0.0; 2],
                lam: lam.to_vec(),
                lock: vec![0; NF],
                slip: vec![0; NF],
                pbias_slip: vec![0.0; NF],
                corr_clock_age: 0.0,
                code: o.code[..NF].to_vec(),
            });
        }
        (bias, slips, sats)
    }

    /// fidelity: the per-epoch `clas_osr_satcorr_update` sweep in ppp_rtk_pos.
    /// It is deliberately outside the valid-observation loop: boundary state
    /// must advance even for satellites or epochs that later fail a residual
    /// gate. `rr_cur` is upstream osr_ctx.saved_rr (the undisplaced filter/SPP
    /// seed position), not the tide-displaced geometry position.
    fn update_sis_states(
        &mut self,
        time: Gtime,
        corr: &ClasCorr,
        nav: &Nav,
        rr_cur: [f64; 3],
        skip_boundary: bool,
        ch: usize,
    ) {
        let t = time.sec as f64 + time.frac;
        for sat in 1..=MAXSAT as i32 {
            let isat = (sat - 1) as usize;
            if corr.prn[isat][0] == 0
                || corr.prn[isat][1] == 0
                || corr.time[isat][0] == 0.0
                || corr.time[isat][1] == 0.0
            {
                continue;
            }
            let Some(eph) = nav.seleph(time, sat, corr.iode[isat]) else {
                continue;
            };
            let Some((rs6, _)) = ephpos6(time, eph) else {
                continue;
            };
            let inp = mrtk_clas::satcorr::SsrCorrInput {
                t0: [corr.time[isat][0], corr.time[isat][1], 0.0],
                udi: [corr.udi[isat][0], corr.udi[isat][1]],
                deph: [corr.deph0[isat], corr.deph1[isat], corr.deph2[isat]],
                ddeph: [0.0; 3],
                dclk: [corr.c0[isat], 0.0, 0.0],
                hrclk: 0.0,
                iod: [corr.iod[isat][0], corr.iod[isat][1], 0],
            };
            let Some((orbit, clk)) = mrtk_clas::satcorr::satcorr_compute(&inp, t, &rs6, &rr_cur)
            else {
                continue;
            };
            update_sis_state(
                &mut self.sis[ch][isat],
                &SisSample {
                    tow: time.tow(),
                    orbit,
                    clk,
                    orb_abs: corr.time[isat][0],
                    clk_abs: corr.time[isat][1],
                    orb_tow: tow_from_abs(corr.time[isat][0]),
                    clk_tow: tow_from_abs(corr.time[isat][1]),
                    iode: corr.iode[isat],
                },
                skip_boundary,
            );
        }
    }

    /// assemble one rover epoch on the primary correction channel. `rr_cur` is
    /// the current receiver position seed (the SPP seed upstream uses for
    /// `ppp_rtk_pos`). Returns `None` when the correction grid/troposphere
    /// interpolation itself is unavailable.
    #[allow(clippy::too_many_arguments)]
    pub fn assemble_epoch(
        &mut self,
        obs: &[MeasObs],
        corr: &ClasCorr,
        grid: &ClasGrid,
        nav: &Nav,
        plan: &SigPlan,
        rr_cur: [f64; 3],
        elmin: f64,
        tidecorr: &TideCfg,
        posopt: [i32; 13],
        rcv_pcv: Option<&Pcv>,
        isb: Option<&IsbTable>,
        ssat: Option<&[crate::resamb::SsatAr]>,
        nf: usize,
    ) -> Option<MeasEpoch> {
        self.assemble_epoch_ch(
            0, obs, corr, grid, nav, plan, rr_cur, elmin, tidecorr, posopt, rcv_pcv, isb, ssat, nf,
        )
    }

    /// assemble one rover epoch for a specific CLAS correction channel. The
    /// SIS, phase-bias continuity and compensatedisp state are channel-local,
    /// matching upstream prtk_ctx cpc/pt0 and clas_osr_ctx comp_* indexing.
    #[allow(clippy::too_many_arguments)]
    pub fn assemble_epoch_ch(
        &mut self,
        ch: usize,
        obs: &[MeasObs],
        corr: &ClasCorr,
        grid: &ClasGrid,
        nav: &Nav,
        plan: &SigPlan,
        rr_cur: [f64; 3],
        elmin: f64,
        tidecorr: &TideCfg,
        posopt: [i32; 13],
        rcv_pcv: Option<&Pcv>,
        isb: Option<&IsbTable>,
        ssat: Option<&[crate::resamb::SsatAr]>,
        nf: usize,
    ) -> Option<MeasEpoch> {
        let ch = ch.min(1);
        let nf = nf.clamp(1, NF);
        if obs.is_empty() {
            return None;
        }
        // fidelity: upstream nav->filreset suppresses pbias repair for the
        // epoch that detects a correction-facility change, while zdres still
        // rewrites continuity for satellites it processes. The wider engine
        // state reset remains a separate rtksvr queue item.
        if self.last_facility[ch] != corr.facility {
            if self.last_facility[ch] != -1 {
                self.pbias_suppress[ch] = true;
            }
            self.last_facility[ch] = corr.facility;
        }
        let suppress_pbias = self.pbias_suppress[ch];
        self.pbias_suppress[ch] = false;
        let time = obs[0].time;
        let t = time.sec as f64 + time.frac;
        self.update_sis_states(time, corr, nav, rr_cur, posopt[9] != 0, ch);
        let mut disp = [0.0; 3];
        if tidecorr.mode != 0 {
            let tutc = time.gpst2utc();
            let optmask = tideopt_mask(tidecorr.mode);
            disp = tidedisp_erp(tutc, &rr_cur, optmask, tidecorr.erp, tidecorr.station_odisp);
            if tidecorr.mode == 3 {
                if let Some(grid_otl) = ocean_tide_clasgrid(time, &rr_cur, grid, tidecorr.oloads) {
                    for i in 0..3 {
                        disp[i] += grid_otl[i];
                    }
                }
            }
        }
        let rr_geo = [
            rr_cur[0] + disp[0],
            rr_cur[1] + disp[1],
            rr_cur[2] + disp[2],
        ];
        let tide_disp = [
            rr_geo[0] - rr_cur[0],
            rr_geo[1] - rr_cur[1],
            rr_geo[2] - rr_cur[2],
        ];
        let pos = ecef2pos(&rr_geo);
        let pos_llh = [pos[0], pos[1]];
        let (ztd_ratio, zwd_ratio) = trop_grid_ratio(corr, grid, t)?;
        let hg = geoidh(&pos_llh);
        let (tdv_user, twv_user) = get_sttv(doy(time), pos_llh[0], pos[2], hg)?;
        let (series, index, weight, gmat, emat) = build_stec_grid(corr, grid)?;
        let gridctx = GridCtx {
            stec_series: &series,
            index: &index,
            weight: &weight,
            gmat: gmat.as_ref(),
            emat: emat.as_deref(),
        };

        let mut ddobs = Vec::new();
        let mut bias_obs = vec![Vec::new(); nf];
        let mut slip_obs = Vec::new();
        let mut reasm = Vec::new();

        for o in obs {
            let sat = o.sat;
            if !(1..=MAXSAT as i32).contains(&sat) {
                continue;
            }
            let Some((sys_enum, _)) = mrtk_io::sig::satno2sysprn(sat) else {
                continue;
            };
            let sysc = navsys_code(sys_enum);
            if !matches!(sys_enum, NavSys::Gps | NavSys::Gal | NavSys::Qzs) {
                continue;
            }
            let isat = (sat - 1) as usize;
            if o.p[0] == 0.0 {
                continue;
            }
            // fidelity: upstream satposs transmission-time iteration. The
            // ephemeris is selected at the observation epoch; the broadcast
            // clock at the first pseudorange transmission estimate then shifts
            // the evaluation epoch once more. Omitting that clock shift moves
            // the broadcast reference orbit by hundreds of milliseconds of
            // along-track motion for large-clock satellites.
            let tt0 = time.timeadd(-o.p[0] / CLIGHT);
            let ciode = corr.iode[isat];
            // fidelity: upstream ephclk() inside satposs selects the nearest
            // ephemeris without the SSR IODE constraint; only the subsequent
            // satpos_ssr() evaluation selects with ciode.
            let Some(eph_clk) = nav.seleph(time, sat, -1) else {
                continue;
            };
            let Some(dt0) = ephclk_with(tt0, eph_clk) else {
                continue;
            };
            let tt = tt0.timeadd(-dt0);
            let Some(eph) = nav.seleph(time, sat, ciode) else {
                continue;
            };
            let Some((mut rs6, dts_pos)) = ephpos6(tt, eph) else {
                continue;
            };
            let mut dts = dts_pos[0];
            let inp = mrtk_clas::satcorr::SsrCorrInput {
                t0: [corr.time[isat][0], corr.time[isat][1], 0.0],
                udi: [corr.udi[isat][0], corr.udi[isat][1]],
                deph: [corr.deph0[isat], corr.deph1[isat], corr.deph2[isat]],
                ddeph: [0.0; 3],
                dclk: [corr.c0[isat], 0.0, 0.0],
                hrclk: 0.0,
                iod: [corr.iod[isat][0], corr.iod[isat][1], 0],
            };
            // fidelity: upstream satposs evaluates the generic SSR correction
            // validity and values at the signal transmission epoch. The CLAS
            // SIS bookkeeping separately uses the observation epoch.
            let tt_abs = tt.sec as f64 + tt.frac;
            let Some((_orb_los, clk_m)) =
                mrtk_clas::satcorr::satcorr_compute(&inp, tt_abs, &rs6, &rr_geo)
            else {
                continue;
            };
            // fidelity: radial/along/cross frame application. CLAS rates are
            // zero in the validated service stream, so deph is the snapshot value.
            let vel = [rs6[3], rs6[4], rs6[5]];
            let vn = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
            if vn == 0.0 {
                continue;
            }
            let ea = [vel[0] / vn, vel[1] / vn, vel[2] / vn];
            let rcross = [
                rs6[1] * vel[2] - rs6[2] * vel[1],
                rs6[2] * vel[0] - rs6[0] * vel[2],
                rs6[0] * vel[1] - rs6[1] * vel[0],
            ];
            let rn = (rcross[0] * rcross[0] + rcross[1] * rcross[1] + rcross[2] * rcross[2]).sqrt();
            if rn == 0.0 {
                continue;
            }
            let ec = [rcross[0] / rn, rcross[1] / rn, rcross[2] / rn];
            let er = [
                ea[1] * ec[2] - ea[2] * ec[1],
                ea[2] * ec[0] - ea[0] * ec[2],
                ea[0] * ec[1] - ea[1] * ec[0],
            ];
            let deph = [corr.deph0[isat], corr.deph1[isat], corr.deph2[isat]];
            for c in 0..3 {
                rs6[c] += -(er[c] * deph[0] + ea[c] * deph[1] + ec[c] * deph[2]);
            }
            dts += clk_m / CLIGHT;

            let rs3 = [rs6[0], rs6[1], rs6[2]];
            let (r, e) = geodist(&rs3, &rr_geo);
            let (_el, azel) = satazel(&pos, &e);
            if azel[1] < elmin {
                continue;
            }

            let mut lam_full = [0.0; NF];
            let mut codes_full = [0i32; NF];
            let mut freqnums = [0i32; NF];
            for f in 0..NF {
                lam_full[f] = sat_lambda(sysc as u32, f, ' ', 0, Some(plan));
                codes_full[f] = o.code[f] as i32;
                freqnums[f] = freq_idx2freq_num(sysc as u32, f, Some(plan));
            }
            // fidelity: upstream SSR arrays are indexed by (code-1), while
            // the correction snapshot is compressed-signal ordered. Expand
            // through the smode row before the corrmeas consistency gates.
            let mut cbias_x = [CSSR_INVALID; 70];
            let mut pbias_x = [CSSR_INVALID; 70];
            for slot in 0..mrtk_clas::ssr::MAXCODE {
                let sm = corr.smode[isat][slot];
                if sm > 0 && (sm as usize) <= mrtk_clas::ssr::MAXCODE {
                    let cb = corr.cbias[isat][slot];
                    if cb > -9000.0 {
                        cbias_x[(sm - 1) as usize] = cb;
                    }
                    let pb = corr.pbias[isat][slot];
                    if pb > -9000.0 {
                        pbias_x[(sm - 1) as usize] = pb;
                    }
                }
            }
            let ssrst = SsrSatState {
                t0: corr.time[isat],
                cbias: cbias_x,
                pbias: pbias_x,
            };
            let Ok(osr) = corrmeas_assemble(corr, &gridctx, &ssrst, sat, t, sysc, &codes_full)
            else {
                continue;
            };
            let mut l3 = [0.0; NF];
            let mut p3 = [0.0; NF];
            let mut lli3 = [0u8; NF];
            let mask = pairmask(sys_enum, &posopt, o);
            for f in 0..NF {
                l3[f] = o.l[f];
                p3[f] = o.p[f];
                lli3[f] = o.lli[f];
                let fr = freqnums[f];
                if l3[f] != 0.0 {
                    l3[f] -= isb_bias(isb, sys_enum, fr, 'L') / lam_full[f].max(1e-9);
                }
                if p3[f] != 0.0 {
                    p3[f] -= isb_bias(isb, sys_enum, fr, 'P');
                }
            }
            apply_l2c_shift(&mut l3, &codes_full, self.l2c_shift_cycles);
            let stec_data_time = series
                .get(index[0])
                .and_then(|s| s.data.iter().find(|d| d.sat == sat))
                .map(|d| d.time_gps_s);
            let mut slip_state = [0u32; NF];
            let mut pbreset = [false; NF];
            if let Some(states) = ssat {
                if let Some(state) = states.get(isat) {
                    for f in 0..NF {
                        slip_state[f] = state.slip.get(f).copied().unwrap_or(0);
                        pbreset[f] = state.pbreset.get(f).copied().unwrap_or(false);
                    }
                }
            }
            let comp = if posopt[5] == 2 {
                let mut compst = lock_compst(&self.compst[ch]);
                compensatedisp_meas(
                    &mut compst,
                    stec_data_time,
                    t,
                    sat,
                    &o.l,
                    &lam_full,
                    &slip_state,
                    &pbreset,
                )
            } else if posopt[5] == 1 {
                let mut compst = lock_compst(&self.compst[ch]);
                compensatedisp(
                    &mut compst,
                    stec_data_time,
                    t,
                    sat,
                    osr.iono,
                    &osr.pbias,
                    &lam_full,
                    &pbreset,
                    sysc,
                    &corr.smode[isat],
                )
            } else {
                [0.0; NF]
            };
            let mut comp_l = [0.0; NF];
            comp_l.copy_from_slice(&comp);
            let mut antr = [0.0; NF];
            if posopt[1] != 0 {
                if let Some(pcv) = rcv_pcv {
                    let dant = antmodel(pcv, &[0.0; 3], &azel, true);
                    for f in 0..NF {
                        let mut antidx =
                            mrtk_models::antenna::freq_num2ant_idx(sys_enum, freqnums[f]);
                        if antidx == 1 && !pcv.var[4].iter().all(|&v| v == 0.0) {
                            antidx = 4;
                        }
                        antr[f] = if antidx >= 0 {
                            dant.get(antidx as usize).copied().unwrap_or(0.0)
                        } else {
                            0.0
                        };
                    }
                }
            }
            let wup = if posopt[2] != 0 {
                phase_windup_clas(&rs6, &rr_geo, &mut self.phw[isat])
            } else {
                0.0
            };
            let scis = self.sis[ch][isat];
            let pbias_tow = tow_from_abs(corr.time[isat][5]);
            let (_, _, iodeflag_raw) = adjust_epoch_hop_flag(
                0.0,
                pbias_tow,
                scis.currtow,
                scis.currsis,
                corr.iode[isat],
                scis.previode,
            );
            let adjust_enabled = posopt[9] == 0;
            let iodeflag = adjust_enabled && iodeflag_raw;
            let base_geom = r - CLIGHT * dts;
            let (r_model, dts_model) = if iodeflag {
                adjust_r_dts(time, sat, corr, nav, &rr_geo, o.p[0], scis.previode)
                    .unwrap_or((r, dts))
            } else {
                (r, dts)
            };
            let geom_delta = (r_model - CLIGHT * dts_model) - base_geom;
            let mut prc = [0.0; NF];
            let mut cpc = [0.0; NF];
            let mut cp_pr = [(0.0, 0.0); NF];
            let mut pbias_slip = [0.0; NF];
            let mut yv = vec![0.0; nf * 2];
            let pbias_cont = self.pbias_cont[ch].clone();
            let pbias_abs = corr.time[isat][5];
            let (orb_det, clk_det) = if scis.tow == time.tow() {
                (scis.orb, scis.clk)
            } else {
                (0.0, 0.0)
            };
            let mut pbias_valid = [false; NF];
            let mut cont = lock_pbias_cont(&pbias_cont);
            for f in 0..nf {
                if osr.pbias[f] == CSSR_INVALID || osr.cbias[f] == CSSR_INVALID {
                    continue;
                }
                pbias_valid[f] = true;
                let fi = if lam_full[0] > 0.0 && lam_full[f] > 0.0 {
                    lam_full[f] / lam_full[0]
                } else {
                    0.0
                };
                let (m_d, m_w) = mrtk_models::atmos::nmf(time, &pos, &azel);
                let trop_corr = prectrop_apply(ztd_ratio, zwd_ratio, tdv_user, twv_user, m_d, m_w);
                // fidelity: upstream applies the SSR code bias on every frequency,
                // including the reference frequency; it is not clock-absorbed here.
                let cb_use = osr.cbias[f];
                let corrpair = assemble_corrections(
                    trop_corr,
                    if posopt[7] != 0 {
                        shapiro(&rs6, &rr_geo)
                    } else {
                        0.0
                    },
                    antr[f],
                    osr.iono,
                    fi,
                    cb_use,
                    osr.pbias[f],
                    wup * lam_full[f],
                    comp_l[f],
                );
                let mut prc_model = corrpair.prc;
                let mut cpc_model = corrpair.cpc;
                if adjust_enabled {
                    (cpc_model, _, _) = adjust_epoch_hop_flag(
                        cpc_model,
                        pbias_tow,
                        scis.currtow,
                        scis.currsis,
                        corr.iode[isat],
                        scis.previode,
                    );
                    (prc_model, _, _) = adjust_epoch_hop_flag(
                        prc_model,
                        pbias_tow,
                        scis.currtow,
                        scis.currsis,
                        corr.iode[isat],
                        scis.previode,
                    );
                }
                let model_corr = CorrMeas {
                    prc: prc_model,
                    cpc: cpc_model,
                };
                prc[f] = prc_model + geom_delta;
                cpc[f] = cpc_model + geom_delta;
                // fidelity: upstream zdres ±100-cycle phase-bias slip repair.
                // The continuity key is the SSR orbit/clock correction plus
                // the fully adjusted CPC correction. A phase-bias generation
                // jump younger than 120 s whose key jumps by 100±5 wavelengths
                // produces a one-shot ambiguity correction in ddres.
                let cpc_key = orb_det - clk_det + cpc[f];
                let dt_pbias = pbias_abs - cont.pt0[isat];
                pbias_slip[f] = if suppress_pbias {
                    0.0
                } else {
                    pbias_slip_repair(cont.cpc[f][isat], cpc_key, lam_full[f], dt_pbias)
                };
                cont.cpc[f][isat] = cpc_key;
                // fidelity: selfreqpair excludes inactive secondary slots from
                // residual rows only; correction/CPC continuity above is still
                // assembled and committed for every opt.nf slot as upstream does.
                /* fidelity: clas_osr_zdres #479 — raw phase and code must both
                exist, then the rover SNR mask is tested with the actual
                frequency index before raw measurements are added. This gate is
                independent of correction/CPC continuity above but conjunction
                with selfreqpair decides whether a residual row is emitted. */
                let raw_valid = lam_full[f] != 0.0 && o.l[f] != 0.0 && o.p[f] != 0.0;
                let snr_masked = mrtk_core::misc::testsnr(0, f, azel[1], o.snr[f], &self.snrmask);
                let active = raw_valid && !snr_masked && (f == 0 || (mask & (1 << (f - 1))) != 0);
                if active {
                    let (modl_ph, modl_pr) = model_rows(r_model, dts_model, &model_corr);
                    cp_pr[f] = (l3[f], p3[f]);
                    yv[f] = l3[f] * lam_full[f] - modl_ph;
                    yv[nf + f] = p3[f] - modl_pr;
                    bias_obs[f].push((sat, l3[f], p3[f], lam_full[f]));
                }
            }
            cont.pt0[isat] = pbias_abs;
            drop(cont);
            /* fidelity: zdres records the receiver observation code for every
             * frequency whose raw phase/code pair survives the SNR gate, before
             * frequency-pair and correction-validity gates suppress residual
             * rows. The shared ssat consumer also uses this field for the
             * upstream L2X/QZSS grouping rules. */
            let mut zdres_code = vec![0; NF];
            for f in 0..nf {
                if lam_full[f] != 0.0
                    && o.l[f] != 0.0
                    && o.p[f] != 0.0
                    && !mrtk_core::misc::testsnr(0, f, azel[1], o.snr[f], &self.snrmask)
                {
                    zdres_code[f] = o.code[f];
                }
            }
            ddobs.push(DdresObs {
                sat,
                sys: sysc,
                y: yv,
                e,
                azel,
                lam: lam_full.to_vec(),
                lock: vec![0; NF],
                slip: vec![0; NF],
                pbias_slip: pbias_slip.to_vec(),
                corr_clock_age: t - corr.time[isat][1],
                code: zdres_code.clone(),
            });
            slip_obs.push(SlipObs {
                sat,
                l: l3.to_vec(),
                lli: lli3.to_vec(),
                lam: lam_full.to_vec(),
            });
            let comp_input = if matches!(posopt[5], 1 | 2) {
                let mut carrier = [0.0; NF];
                carrier.copy_from_slice(&o.l[..NF]);
                let mut smode = [0; NF];
                for (dst, src) in smode.iter_mut().zip(corr.smode[isat].iter()) {
                    *dst = *src;
                }
                let mut pbias = [0.0; NF];
                pbias.copy_from_slice(&osr.pbias[..NF]);
                Some(CompReasmInput {
                    mode: posopt[5],
                    stec_data_time,
                    carrier,
                    iono: osr.iono,
                    pbias,
                    smode,
                })
            } else {
                None
            };
            reasm.push(ReasmSat {
                sat,
                sys: sysc,
                nf,
                rs: rs6,
                dts,
                prc,
                cpc,
                cp_pr,
                lam: lam_full.to_vec(),
                comp,
                comp_input,
                compst: Some(self.compst[ch].clone()),
                pbias_cont: Some(pbias_cont),
                pbias_time: pbias_abs,
                pbias_orb_clk: (orb_det, clk_det),
                pbias_valid,
                pbias_suppress: suppress_pbias,
                code: zdres_code,
            });
        }
        if ddobs.is_empty() {
            return None;
        }
        let tropmapf_base = ddobs
            .iter()
            .map(|o| mrtk_models::atmos::nmf(time, &pos, &[o.azel[0], o.azel[1]]).1)
            .collect();
        Some(MeasEpoch {
            obs: ddobs,
            bias_obs,
            slip_obs,
            tropmapf_base,
            reasm,
            rr_geo,
            tide_disp,
            time_gps_s: t,
        })
    }

    /// assemble one VRS pseudo-observation epoch. fidelity: clas_ssr2osr with
    /// y==NULL plus the generation-side fill loop. Unlike the rover assembler,
    /// compressed CSSR signal order is preserved and model pseudo-observations
    /// are emitted directly instead of residuals against receiver measurements.
    #[allow(clippy::too_many_arguments)]
    pub fn assemble_vrs_epoch(
        &mut self,
        obs: &[MeasObs],
        corr: &ClasCorr,
        grid: &ClasGrid,
        nav: &Nav,
        plan: &SigPlan,
        rr_cur: [f64; 3],
        elmin: f64,
        tidecorr: &TideCfg,
        posopt: [i32; 13],
        rnxopt: &str,
        rcv_pcv: Option<&Pcv>,
    ) -> Option<VrsEpoch> {
        let ch = 0usize;
        if obs.is_empty() {
            return None;
        }
        let time = obs[0].time;
        let t = time.sec as f64 + time.frac;
        // fidelity: upstream clas_ssr2osr never calls clas_osr_satcorr_update()
        // in its generation path (unlike the rover PPP-RTK engine), so the
        // generation-side SIS states remain at their zero initialization.
        // Running the rover update here creates false ±centimetre PRC/CPC jumps
        // exactly at 30 s correction-reference epochs.
        let mut disp = [0.0; 3];
        if tidecorr.mode != 0 {
            let tutc = time.gpst2utc();
            let optmask = tideopt_mask(tidecorr.mode);
            disp = tidedisp_erp(tutc, &rr_cur, optmask, tidecorr.erp, tidecorr.station_odisp);
            if tidecorr.mode == 3 {
                if let Some(grid_otl) = ocean_tide_clasgrid(time, &rr_cur, grid, tidecorr.oloads) {
                    for i in 0..3 {
                        disp[i] += grid_otl[i];
                    }
                }
            }
        }
        let rr_geo = [
            rr_cur[0] + disp[0],
            rr_cur[1] + disp[1],
            rr_cur[2] + disp[2],
        ];
        let tide_disp = [
            rr_geo[0] - rr_cur[0],
            rr_geo[1] - rr_cur[1],
            rr_geo[2] - rr_cur[2],
        ];
        let pos = ecef2pos(&rr_geo);
        let pos_llh = [pos[0], pos[1]];
        let (ztd_ratio, zwd_ratio) = trop_grid_ratio(corr, grid, t)?;
        let hg = geoidh(&pos_llh);
        let (tdv_user, twv_user) = get_sttv(doy(time), pos_llh[0], pos[2], hg)?;
        let (series, index, weight, gmat, emat) = build_stec_grid(corr, grid)?;
        let gridctx = GridCtx {
            stec_series: &series,
            index: &index,
            weight: &weight,
            gmat: gmat.as_ref(),
            emat: emat.as_deref(),
        };
        let mut out_sats = Vec::new();

        for o in obs {
            let sat = o.sat;
            if !(1..=MAXSAT as i32).contains(&sat) || o.p[0] == 0.0 {
                continue;
            }
            let Some((sys_enum, _)) = mrtk_io::sig::satno2sysprn(sat) else {
                continue;
            };
            if !matches!(sys_enum, NavSys::Gps | NavSys::Gal | NavSys::Qzs) {
                continue;
            }
            let sysc = navsys_code(sys_enum);
            let isat = (sat - 1) as usize;
            if isat >= corr.smode.len() {
                continue;
            }
            let (out_codes, ns, l1idx) =
                osr_vrs_codes(corr, isat, sysc as u32, &posopt, rnxopt, Some(plan));
            if ns == 0 {
                continue;
            }
            // fidelity: satposs(EPHOPT_SSRAPC) transmission-time iteration.
            let tt0 = time.timeadd(-o.p[0] / CLIGHT);
            let ciode = corr.iode[isat];
            // fidelity: upstream ephclk() inside satposs selects the nearest
            // ephemeris without the SSR IODE constraint; only the subsequent
            // satpos_ssr() evaluation selects with ciode.
            let Some(eph_clk) = nav.seleph(time, sat, -1) else {
                continue;
            };
            let Some(dt0) = ephclk_with(tt0, eph_clk) else {
                continue;
            };
            let tt = tt0.timeadd(-dt0);
            let Some(eph) = nav.seleph(time, sat, ciode) else {
                continue;
            };
            let Some((mut rs6, dts_pos)) = ephpos6(tt, eph) else {
                continue;
            };
            let mut dts = dts_pos[0];
            // fidelity: generic satpos_ssr rejects an orbit/clock IOD mismatch;
            // this is deliberately stricter than the rover CLAS residual lane.
            if corr.iod[isat][0] != corr.iod[isat][1] {
                continue;
            }
            let inp = mrtk_clas::satcorr::SsrCorrInput {
                t0: [corr.time[isat][0], corr.time[isat][1], 0.0],
                udi: [corr.udi[isat][0], corr.udi[isat][1]],
                deph: [corr.deph0[isat], corr.deph1[isat], corr.deph2[isat]],
                ddeph: [0.0; 3],
                dclk: [corr.c0[isat], 0.0, 0.0],
                hrclk: 0.0,
                iod: [corr.iod[isat][0], corr.iod[isat][1], 0],
            };
            let Some((_orb_los, clk_m)) =
                mrtk_clas::satcorr::satcorr_compute(&inp, t, &rs6, &rr_geo)
            else {
                continue;
            };
            let (er, ea, ec) = rac_frame(&rs6)?;
            let deph = [corr.deph0[isat], corr.deph1[isat], corr.deph2[isat]];
            for c in 0..3 {
                rs6[c] += -(er[c] * deph[0] + ea[c] * deph[1] + ec[c] * deph[2]);
            }
            dts += clk_m / CLIGHT;

            let rs3 = [rs6[0], rs6[1], rs6[2]];
            let (r, e) = geodist(&rs3, &rr_geo);
            if r <= 0.0 {
                continue;
            }
            let (_el, azel) = satazel(&pos, &e);
            if azel[1] < elmin {
                continue;
            }
            let svh = eph.svh;
            if svh != 0 && sys_enum != NavSys::Qzs {
                continue;
            }

            let mut lam = [0.0; 10];
            let mut codes_i32 = [0i32; 10];
            for j in 0..10 {
                // fidelity: zdres copies the unfiltered corr->smode list; the
                // selected-L1 suppression is applied only when clas_ssr2osr
                // fills output observations. compensatedisp therefore sees the
                // biases of both L1 signals in compressed signal order.
                codes_i32[j] = if j < ns { corr.smode[isat][j] } else { 0 };
                if codes_i32[j] > 0 && codes_i32[j] <= u8::MAX as i32 {
                    let freq = code2freq(sysc as u32, codes_i32[j] as u8, 0, Some(plan));
                    lam[j] = if freq > 0.0 { CLIGHT / freq } else { 0.0 };
                }
            }
            let mut cbias_x = [CSSR_INVALID; 70];
            let mut pbias_x = [CSSR_INVALID; 70];
            for slot in 0..mrtk_clas::ssr::MAXCODE {
                let sm = corr.smode[isat][slot];
                if sm > 0 && (sm as usize) <= mrtk_clas::ssr::MAXCODE {
                    let cb = corr.cbias[isat][slot];
                    if cb > -9000.0 {
                        cbias_x[(sm - 1) as usize] = cb;
                    }
                    let pb = corr.pbias[isat][slot];
                    if pb > -9000.0 {
                        pbias_x[(sm - 1) as usize] = pb;
                    }
                }
            }
            let ssrst = SsrSatState {
                t0: corr.time[isat],
                cbias: cbias_x,
                pbias: pbias_x,
            };
            let Ok(osr) = corrmeas_assemble(corr, &gridctx, &ssrst, sat, t, sysc, &codes_i32[..ns])
            else {
                continue;
            };
            let stec_data_time = series
                .get(index[0])
                .and_then(|ser| ser.data.iter().find(|d| d.sat == sat))
                .map(|d| d.time_gps_s);
            let comp = if posopt[5] == 1 {
                let mut compst = lock_compst(&self.compst[ch]);
                compensatedisp_sig(
                    &mut compst,
                    stec_data_time,
                    t,
                    sat,
                    osr.iono,
                    &osr.pbias[..ns],
                    &lam[..ns],
                    &[false; NF],
                    sysc,
                    &corr.smode[isat],
                    l1idx.unwrap_or(0),
                )
            } else {
                [0.0; NF]
            };
            let mut antr = [0.0; 10];
            if posopt[1] != 0 {
                if let Some(pcv) = rcv_pcv {
                    let dant = antmodel(pcv, &[0.0; 3], &azel, true);
                    for (j, antr_j) in antr.iter_mut().enumerate().take(ns) {
                        let freq_num = code2freq_num(out_codes[j]);
                        let mut antidx = mrtk_models::antenna::freq_num2ant_idx(sys_enum, freq_num);
                        if antidx == 1 && !pcv.var[4].iter().all(|&v| v == 0.0) {
                            antidx = 4;
                        }
                        *antr_j = if antidx >= 0 {
                            dant.get(antidx as usize).copied().unwrap_or(0.0)
                        } else {
                            0.0
                        };
                    }
                }
            }
            let wup = phase_windup_clas(&rs6, &rr_geo, &mut self.phw[isat]);
            let relatv = if posopt[7] != 0 {
                shapiro(&rs6, &rr_geo)
            } else {
                0.0
            };
            let (m_d, m_w) = mrtk_models::atmos::nmf(time, &pos, &azel);
            let trop_corr = prectrop_apply(ztd_ratio, zwd_ratio, tdv_user, twv_user, m_d, m_w);
            let scis = self.sis[ch][isat];
            let pbias_tow = tow_from_abs(corr.time[isat][5]);
            let (_, _, iodeflag_raw) = adjust_epoch_hop_flag(
                0.0,
                pbias_tow,
                scis.currtow,
                scis.currsis,
                corr.iode[isat],
                scis.previode,
            );
            let adjust_enabled = posopt[9] == 0;
            let iodeflag = adjust_enabled && iodeflag_raw;
            let base_geom = r - CLIGHT * dts;
            let (r_model, dts_model) = if iodeflag {
                adjust_r_dts(time, sat, corr, nav, &rr_geo, o.p[0], scis.previode)
                    .unwrap_or((r, dts))
            } else {
                (r, dts)
            };
            let geom_delta = (r_model - CLIGHT * dts_model) - base_geom;
            let pbias_abs = corr.time[isat][5];
            let (orb_det, clk_det) = if scis.tow == time.tow() {
                (scis.orb, scis.clk)
            } else {
                (0.0, 0.0)
            };
            let pbias_cont = self.pbias_cont[ch].clone();
            let mut cont = lock_pbias_cont(&pbias_cont);
            let mut vp = [0.0; 10];
            let mut vc = [0.0; 10];
            let mut vofst = [0.0; 10];
            let mut vpbias = [0.0; 10];
            let mut vcbias = [0.0; 10];
            let mut vcpc = [0.0; 10];
            let mut vprc = [0.0; 10];
            for j in 0..ns {
                if out_codes[j] == 0
                    || osr.pbias[j] == CSSR_INVALID
                    || osr.cbias[j] == CSSR_INVALID
                    || lam[j] == 0.0
                {
                    continue;
                }
                let fi = if lam[0] > 0.0 { lam[j] / lam[0] } else { 0.0 };
                let corrpair = assemble_corrections(
                    trop_corr,
                    relatv,
                    antr[j],
                    osr.iono,
                    fi,
                    osr.cbias[j],
                    osr.pbias[j],
                    wup * lam[j],
                    comp.get(j).copied().unwrap_or(0.0),
                );
                let mut prc_model = corrpair.prc;
                let mut cpc_model = corrpair.cpc;
                if adjust_enabled {
                    (cpc_model, _, _) = adjust_epoch_hop_flag(
                        cpc_model,
                        pbias_tow,
                        scis.currtow,
                        scis.currsis,
                        corr.iode[isat],
                        scis.previode,
                    );
                    (prc_model, _, _) = adjust_epoch_hop_flag(
                        prc_model,
                        pbias_tow,
                        scis.currtow,
                        scis.currsis,
                        corr.iode[isat],
                        scis.previode,
                    );
                }
                let cpc_corr = cpc_model + geom_delta;
                let prc_corr = prc_model + geom_delta;
                // fidelity: upstream cpctmp continuity uses orbit-clock plus
                // the fully geometry-adjusted CPC correction term.
                let key = orb_det - clk_det + cpc_corr;
                let dt_pbias = pbias_abs - cont.pt0[isat];
                let idx = j * MAXSAT + isat;
                self.pbias_ofst[ch][idx] = if dt_pbias != 0.0 && dt_pbias.abs() < 120.0 {
                    let dcpc = key - cont.cpc[j][isat];
                    if dcpc >= 95.0 * lam[j] && dcpc < 105.0 * lam[j] {
                        self.pbias_ofst[ch][idx] - 100.0
                    } else if dcpc <= -95.0 * lam[j] && dcpc > -105.0 * lam[j] {
                        self.pbias_ofst[ch][idx] + 100.0
                    } else {
                        self.pbias_ofst[ch][idx]
                    }
                } else {
                    0.0
                };
                cont.cpc[j][isat] = key;
                let model_corr = CorrMeas {
                    prc: prc_corr,
                    cpc: cpc_corr,
                };
                let (modl_ph, modl_pr) = model_rows(r_model, dts_model, &model_corr);
                vc[j] = modl_ph;
                vp[j] = modl_pr;
                vofst[j] = self.pbias_ofst[ch][idx];
                vpbias[j] = osr.pbias[j];
                vcbias[j] = osr.cbias[j];
                vcpc[j] = cpc_corr;
                vprc[j] = prc_corr;
            }
            cont.pt0[isat] = pbias_abs;
            drop(cont);

            // fidelity: QZS per-signal LNAV health mask 0x2C. Other systems
            // were excluded above; zero only the unhealthy bands here.
            if sys_enum == NavSys::Qzs && svh & 0x2c != 0 {
                for j in 0..ns {
                    let band = code2freq_num(out_codes[j]);
                    if (band == 1 && svh & 0x20 != 0)
                        || (band == 2 && svh & 0x08 != 0)
                        || (band == 5 && svh & 0x04 != 0)
                    {
                        vp[j] = 0.0;
                        vc[j] = 0.0;
                    }
                }
            }
            if vp.iter().take(ns).all(|&v| v == 0.0) && vc.iter().take(ns).all(|&v| v == 0.0) {
                continue;
            }
            out_sats.push(VrsSatMeas {
                sat,
                sys: sysc,
                ns,
                code: out_codes,
                lam,
                p: vp,
                c: vc,
                pbias_ofst: vofst,
                pbias: vpbias,
                cbias: vcbias,
                trop: trop_corr,
                iono: osr.iono,
                cpc_corr: vcpc,
                prc_corr: vprc,
                sis: scis.currsis,
                azel,
            });
        }
        if out_sats.is_empty() {
            return None;
        }
        Some(VrsEpoch {
            sats: out_sats,
            rr_geo,
            tide_disp,
            time_gps_s: t,
        })
    }

    /// upstream SND-pass reassembly: geometric range/los/azel are recomputed
    /// with `rr_new`; correction terms captured in the first pass are preserved
    /// except compensatedisp, whose pbreset/slip gates upstream re-evaluates on
    /// every zdres pass. The first-pass tide displacement is reapplied.
    pub fn reassemble(
        reasm: &[ReasmSat],
        rr_cur_new: [f64; 3],
        tide_disp: [f64; 3],
        elmin: f64,
        time: Gtime,
        ssat: &[crate::resamb::SsatAr],
    ) -> (Vec<DdresObs>, BiasObs, Vec<f64>) {
        let rr_geo = [
            rr_cur_new[0] + tide_disp[0],
            rr_cur_new[1] + tide_disp[1],
            rr_cur_new[2] + tide_disp[2],
        ];
        let posll = ecef2pos(&rr_geo);
        let mut out = Vec::new();
        let mut bias = vec![Vec::new(); NF];
        let mut mapfs = Vec::new();
        for sat in reasm {
            let rs3 = [sat.rs[0], sat.rs[1], sat.rs[2]];
            let (r, e) = geodist(&rs3, &rr_geo);
            let (_, azel) = satazel(&posll, &e);
            if azel[1] < elmin {
                continue;
            }
            let mut yv = vec![0.0; sat.nf * 2];
            let mut cpc = sat.cpc;
            if let (Some(input), Some(compst)) = (&sat.comp_input, &sat.compst) {
                let isat = (sat.sat - 1).max(0) as usize;
                let mut pbreset = [false; NF];
                let mut slip = [0u32; NF];
                if let Some(state) = ssat.get(isat) {
                    for f in 0..NF {
                        pbreset[f] = state.pbreset.get(f).copied().unwrap_or(false);
                        slip[f] = state.slip.get(f).copied().unwrap_or(0);
                    }
                }
                let time_abs = time.sec as f64 + time.frac;
                let mut compst = lock_compst(compst);
                let comp_new = if input.mode == 2 {
                    compensatedisp_meas(
                        &mut compst,
                        input.stec_data_time,
                        time_abs,
                        sat.sat,
                        &input.carrier,
                        &sat.lam,
                        &slip,
                        &pbreset,
                    )
                } else {
                    compensatedisp(
                        &mut compst,
                        input.stec_data_time,
                        time_abs,
                        sat.sat,
                        input.iono,
                        &input.pbias,
                        &sat.lam,
                        &pbreset,
                        sat.sys,
                        &input.smode,
                    )
                };
                for f in 0..NF {
                    cpc[f] += comp_new[f] - sat.comp[f];
                }
            }
            let mut pbias_repair = [0.0; NF];
            if let Some(cont_arc) = &sat.pbias_cont {
                let isat = (sat.sat - 1).max(0) as usize;
                let mut cont = lock_pbias_cont(cont_arc);
                for f in 0..NF {
                    if !sat.pbias_valid[f] {
                        continue;
                    }
                    let key = sat.pbias_orb_clk.0 - sat.pbias_orb_clk.1 + cpc[f];
                    let dt_pbias = sat.pbias_time - cont.pt0[isat];
                    pbias_repair[f] = if sat.pbias_suppress {
                        0.0
                    } else {
                        pbias_slip_repair(cont.cpc[f][isat], key, sat.lam[f], dt_pbias)
                    };
                    cont.cpc[f][isat] = key;
                }
                cont.pt0[isat] = sat.pbias_time;
            }
            for f in 0..sat.nf {
                if sat.lam[f] == 0.0 || sat.cp_pr[f].0 == 0.0 {
                    continue;
                }
                let cm = mrtk_clas::zdres::CorrMeas {
                    prc: sat.prc[f],
                    cpc: cpc[f],
                };
                let (modl_ph, modl_pr) = model_rows(r, sat.dts, &cm);
                yv[f] = sat.cp_pr[f].0 * sat.lam[f] - modl_ph;
                yv[sat.nf + f] = sat.cp_pr[f].1 - modl_pr;
                bias[f].push((sat.sat, sat.cp_pr[f].0, sat.cp_pr[f].1, sat.lam[f]));
            }
            out.push(DdresObs {
                sat: sat.sat,
                sys: sat.sys,
                y: yv,
                e,
                azel,
                lam: sat.lam.clone(),
                lock: vec![0; NF],
                slip: vec![0; NF],
                pbias_slip: pbias_repair.to_vec(),
                corr_clock_age: 0.0,
                code: sat.code.clone(),
            });
            mapfs.push(
                mrtk_models::atmos::nmf(time, &[posll[0], posll[1], posll[2]], &[azel[0], azel[1]])
                    .1,
            );
        }
        (out, bias, mapfs)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        apply_l2c_shift, pbias_slip_repair, tideopt_mask, CompReasmInput, MeasAssembler, PbiasCont,
        ReasmSat, NF,
    };

    #[test]
    fn reassemble_consumes_pbreset_and_zeroes_persistent_comp_coefficient() {
        use crate::resamb::SsatAr;
        use mrtk_clas::compdisp::CompState;
        use std::sync::{Arc, Mutex};

        let time = Gtime::gpst(0, 1010.0);
        let time_abs = time.sec as f64 + time.frac;
        let mut compst_inner = CompState::default();
        compst_inner.comp_t0[0] = time_abs - 10.0;
        compst_inner.comp_coef[0] = 0.001;
        let compst = Arc::new(Mutex::new(compst_inner));
        let lam = vec![0.19029, 0.24421, 0.0];
        let fi = lam[1] / lam[0];
        let comp0 = 1.0 / (1.0 - fi * fi) * 0.001 * 10.0;
        let input = CompReasmInput {
            mode: 1,
            stec_data_time: None,
            carrier: [0.0; NF],
            iono: 1.0,
            pbias: [0.1; NF],
            smode: [1, 20, 0, 0, 0],
        };
        let sat = ReasmSat {
            sat: 1,
            sys: 1,
            nf: 3,
            rs: [20_000_000.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            dts: 0.0,
            prc: [0.0; NF],
            cpc: [comp0, 0.0, 0.0, 0.0, 0.0],
            cp_pr: [
                (1000.0, 100.0),
                (1000.0, 100.0),
                (0.0, 0.0),
                (0.0, 0.0),
                (0.0, 0.0),
            ],
            lam,
            comp: [comp0, 0.0, 0.0, 0.0, 0.0],
            comp_input: Some(input),
            compst: Some(compst.clone()),
            pbias_cont: None,
            pbias_time: 0.0,
            pbias_orb_clk: (0.0, 0.0),
            pbias_valid: [false; NF],
            pbias_suppress: false,
            code: vec![0; NF],
        };
        let make_ssat = |reset: bool| {
            vec![SsatAr {
                vs: false,
                az: 0.0,
                outc: vec![0; NF],
                sys: 1,
                lock: vec![0; NF],
                slip: vec![0; NF],
                pbreset: vec![reset, false, false],
                vsat: vec![false; NF],
                el: 0.0,
                fix: vec![0; NF],
                resp: vec![0.0; NF],
                resc: vec![0.0; NF],
                snr: vec![0; NF],
                slipc: vec![0; NF],
                rejc: vec![0; NF],
                code: vec![0; NF],
            }]
        };
        let rr = [6_378_137.0, 0.0, 0.0];
        let (before, _, _) = MeasAssembler::reassemble(
            std::slice::from_ref(&sat),
            rr,
            [0.0; 3],
            0.0,
            time,
            &make_ssat(false),
        );
        let (after, _, _) = MeasAssembler::reassemble(
            std::slice::from_ref(&sat),
            rr,
            [0.0; 3],
            0.0,
            time,
            &make_ssat(true),
        );
        assert!(
            ((after[0].y[0] - before[0].y[0]) - comp0).abs() < 1e-9,
            "pbreset must remove the first-pass compensation from nonlinear reassembly: before={} after={} comp={}",
            before[0].y[0],
            after[0].y[0],
            comp0
        );
        assert_eq!(
            compst.lock().unwrap().comp_coef[0],
            0.0,
            "upstream compensatedisp persistently zeroes the displacement coefficient"
        );
    }

    #[test]
    fn reassemble_commits_recomputed_pbias_continuity_key() {
        use crate::resamb::SsatAr;
        use mrtk_clas::compdisp::CompState;
        use std::sync::{Arc, Mutex};

        let time = Gtime::gpst(0, 1010.0);
        let time_abs = time.sec as f64 + time.frac;
        let lam = vec![0.19029, 0.24421, 0.0];
        let fi = lam[1] / lam[0];
        let comp0 = 1.0 / (1.0 - fi * fi) * 0.001 * 10.0;
        let mut compst_inner = CompState::default();
        compst_inner.comp_t0[0] = time_abs - 10.0;
        compst_inner.comp_coef[0] = 0.001;
        let compst = Arc::new(Mutex::new(compst_inner));
        let cont = Arc::new(Mutex::new(PbiasCont::default()));
        cont.lock().unwrap().cpc[0][0] = comp0;
        cont.lock().unwrap().pt0[0] = 1000.0;
        let input = CompReasmInput {
            mode: 1,
            stec_data_time: None,
            carrier: [0.0; NF],
            iono: 1.0,
            pbias: [0.1; NF],
            smode: [1, 20, 0, 0, 0],
        };
        let sat = ReasmSat {
            sat: 1,
            sys: 1,
            nf: 3,
            rs: [20_000_000.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            dts: 0.0,
            prc: [0.0; NF],
            cpc: [comp0, 0.0, 0.0, 0.0, 0.0],
            cp_pr: [
                (1000.0, 100.0),
                (1000.0, 100.0),
                (0.0, 0.0),
                (0.0, 0.0),
                (0.0, 0.0),
            ],
            lam,
            comp: [comp0, 0.0, 0.0, 0.0, 0.0],
            comp_input: Some(input),
            compst: Some(compst),
            pbias_cont: Some(cont.clone()),
            pbias_time: 1000.0,
            pbias_orb_clk: (0.0, 0.0),
            pbias_valid: [true, false, false, false, false],
            pbias_suppress: false,
            code: vec![0; NF],
        };
        let ssat = vec![SsatAr {
            vs: false,
            az: 0.0,
            outc: vec![0; NF],
            sys: 1,
            lock: vec![0; NF],
            slip: vec![0; NF],
            pbreset: vec![true, false, false, false, false],
            vsat: vec![false; NF],
            el: 0.0,
            fix: vec![0; NF],
            resp: vec![0.0; NF],
            resc: vec![0.0; NF],
            snr: vec![0; NF],
            slipc: vec![0; NF],
            rejc: vec![0; NF],
            code: vec![0; NF],
        }];
        let (out, _, _) = MeasAssembler::reassemble(
            std::slice::from_ref(&sat),
            [6_378_137.0, 0.0, 0.0],
            [0.0; 3],
            0.0,
            time,
            &ssat,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(
            cont.lock().unwrap().cpc[0][0],
            0.0,
            "upstream postfit zdres commits the continuity key after pbreset removes compL"
        );
    }

    #[test]
    fn reassemble_meas_mode_skips_compensation_on_pbreset() {
        use crate::resamb::SsatAr;
        use mrtk_clas::compdisp::CompState;
        use std::sync::{Arc, Mutex};

        let time = Gtime::gpst(0, 1010.0);
        let time_abs = time.sec as f64 + time.frac;
        let lam = vec![0.19029, 0.24421, 0.0];
        let carrier = [1000.0, 900.0, 0.0, 0.0, 0.0];
        let mut compst_inner = CompState::default();
        compst_inner.comp_t0[0] = time_abs - 10.0;
        compst_inner.comp_b0[0] = 995.0 * lam[0];
        compst_inner.comp_b0[1] = 895.0 * lam[1];
        let compst = Arc::new(Mutex::new(compst_inner));
        let fi = lam[1] / lam[0];
        let dgf = carrier[0] * lam[0] - carrier[1] * lam[1] - (995.0 * lam[0] - 895.0 * lam[1]);
        let comp0 = 1.0 / (1.0 - fi * fi) * dgf;
        let input = CompReasmInput {
            mode: 2,
            stec_data_time: None,
            carrier,
            iono: 0.0,
            pbias: [0.0; NF],
            smode: [0; NF],
        };
        let sat = ReasmSat {
            sat: 1,
            sys: 1,
            nf: 3,
            rs: [20_000_000.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            dts: 0.0,
            prc: [0.0; NF],
            cpc: [comp0, 0.0, 0.0, 0.0, 0.0],
            cp_pr: [
                (carrier[0], 100.0),
                (carrier[1], 100.0),
                (0.0, 0.0),
                (0.0, 0.0),
                (0.0, 0.0),
            ],
            lam,
            comp: [comp0, 0.0, 0.0, 0.0, 0.0],
            comp_input: Some(input),
            compst: Some(compst),
            pbias_cont: None,
            pbias_time: 0.0,
            pbias_orb_clk: (0.0, 0.0),
            pbias_valid: [false; NF],
            pbias_suppress: false,
            code: vec![0; NF],
        };
        let make_ssat = |reset: bool| {
            vec![SsatAr {
                vs: false,
                az: 0.0,
                outc: vec![0; NF],
                sys: 1,
                lock: vec![0; NF],
                slip: vec![0; NF],
                pbreset: vec![reset, false, false],
                vsat: vec![false; NF],
                el: 0.0,
                fix: vec![0; NF],
                resp: vec![0.0; NF],
                resc: vec![0.0; NF],
                snr: vec![0; NF],
                slipc: vec![0; NF],
                rejc: vec![0; NF],
                code: vec![0; NF],
            }]
        };
        let rr = [6_378_137.0, 0.0, 0.0];
        let (before, _, _) = MeasAssembler::reassemble(
            std::slice::from_ref(&sat),
            rr,
            [0.0; 3],
            0.0,
            time,
            &make_ssat(false),
        );
        let (after, _, _) = MeasAssembler::reassemble(
            std::slice::from_ref(&sat),
            rr,
            [0.0; 3],
            0.0,
            time,
            &make_ssat(true),
        );
        assert!(
            ((after[0].y[0] - before[0].y[0]) - comp0).abs() < 1e-9,
            "meas-mode pbreset must skip the nonlinearly reassembled GF compensation"
        );
    }

    #[test]
    fn compensation_state_is_correction_channel_owned() {
        let asm = MeasAssembler::default();
        assert!(
            !std::sync::Arc::ptr_eq(&asm.compst[0], &asm.compst[1]),
            "upstream clas_osr_ctx_t comp_* state is indexed by SSR correction channel"
        );
    }

    #[test]
    fn pbias_slip_repair_matches_upstream_window_and_signs() {
        let lam = 0.19;
        assert_eq!(pbias_slip_repair(0.0, 100.0 * lam, lam, 30.0), -100.0);
        assert_eq!(pbias_slip_repair(0.0, -100.0 * lam, lam, 30.0), 100.0);
        assert_eq!(pbias_slip_repair(0.0, 94.9 * lam, lam, 30.0), 0.0);
        assert_eq!(pbias_slip_repair(0.0, 105.0 * lam, lam, 30.0), 0.0);
        assert_eq!(pbias_slip_repair(0.0, 100.0 * lam, lam, 0.0), 0.0);
        assert_eq!(pbias_slip_repair(0.0, 100.0 * lam, lam, 120.0), 0.0);
    }
    use mrtk_clas::corr::ClasCorr;
    use mrtk_core::time::Gtime;

    #[test]
    fn sis_update_with_real_ephemeris_tracks_25_to_5_boundary() {
        let nav = mrtk_io::rinex_nav::read_rinex_nav(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/sept_2019239.nav"
        )))
        .unwrap();
        let sat = 26;
        let isat = (sat - 1) as usize;
        let rr = [-3957240.1233, 3310370.8778, 3737527.7041];
        let abs = |tow: f64| Gtime::gpst(2068, tow).sec as f64;
        let mut corr = ClasCorr::default();
        corr.iode[isat] = 44;
        corr.prn[isat][0] = 26;
        corr.prn[isat][1] = 26;
        corr.udi[isat][0] = 30.0;
        corr.udi[isat][1] = 5.0;
        corr.deph0[isat] = 0.0;
        corr.deph1[isat] = 0.0;
        corr.deph2[isat] = 0.0;
        let mut asm = MeasAssembler::default();

        corr.time[isat][0] = abs(230430.0);
        corr.time[isat][1] = abs(230455.0);
        corr.c0[isat] = 0.10;
        asm.update_sis_states(Gtime::gpst(2068, 230455.0), &corr, &nav, rr, false, 0);
        let sc = asm.sis[0][isat];
        assert_eq!(sc.prevtow, 230455.0, "25 s stagger saves pre-hop SIS");
        assert_eq!(sc.previode, 44);
        assert!((sc.prevsis + 0.10).abs() < 1e-9, "prevsis {}", sc.prevsis);

        corr.time[isat][0] = abs(230460.0);
        corr.time[isat][1] = abs(230460.0);
        corr.c0[isat] = 0.20;
        asm.update_sis_states(Gtime::gpst(2068, 230460.0), &corr, &nav, rr, false, 0);
        let sc = asm.sis[0][isat];
        assert_eq!(sc.currtow, 230460.0, "equal epochs close the hop");
        assert!((sc.currsis + 0.10).abs() < 1e-9, "currsis {}", sc.currsis);
    }

    #[test]
    fn adjust_r_dts_previous_iode_recomputes_finite_geometry() {
        let nav = mrtk_io::rinex_nav::read_rinex_nav(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/sept_2019239.nav"
        )))
        .unwrap();
        let mut corr = ClasCorr::default();
        let sat = 26;
        let isat = (sat - 1) as usize;
        corr.deph0[isat] = 0.02;
        corr.deph1[isat] = -0.01;
        corr.deph2[isat] = 0.03;
        corr.c0[isat] = 0.15;
        let rr = [-3957240.1233, 3310370.8778, 3737527.7041];
        let out = super::adjust_r_dts(
            Gtime::gpst(2068, 230460.0),
            sat,
            &corr,
            &nav,
            &rr,
            22_000_000.0,
            44,
        )
        .expect("previous-IODE ephemeris geometry");
        assert!(out.0 > 1.9e7 && out.0 < 2.6e7, "range {}", out.0);
        assert!(out.1.abs() < 1e-2, "clock {} s", out.1);

        // regression for the 2ch merge oracle root cause: upstream
        // adjust_r_dts uses plain ephpos/eph2pos clock arithmetic, not the
        // finite-difference SSR clock recomputation used by satpos_ssr.
        let time = Gtime::gpst(2068, 230460.0);
        let mut dts_time = time.timeadd(-22_000_000.0 / super::CLIGHT);
        let eph0 = nav.seleph(dts_time, sat, 44).unwrap();
        let dt0 = super::ephclk_with(dts_time, eph0).unwrap();
        dts_time = dts_time.timeadd(-dt0);
        let eph = nav.seleph(time, sat, 44).unwrap();
        let analytic = super::satpos_eph(dts_time, eph).dts + corr.c0[isat] / super::CLIGHT;
        assert_eq!(
            out.1.to_bits(),
            analytic.to_bits(),
            "adjust_r_dts must keep the analytic eph2pos clock"
        );
    }

    #[test]
    fn real_epoch_sis_adjustment_shifts_corrections_by_currsis() {
        use mrtk_clas::corr::{StecData, ZwdData};
        use mrtk_clas::gridsel::ClasGrid;
        use mrtk_io::sigplan::{obs2code, SigPlan};

        fn rinex_meas(o: &mrtk_io::rinex_obs::Obs) -> super::MeasObs {
            let mut out = super::MeasObs {
                time: o.time,
                sat: o.sat,
                ..Default::default()
            };
            for slot in 0..mrtk_io::sig::NFREQ {
                let packed = o.code[slot];
                if packed == 0 {
                    continue;
                }
                let label = [(packed >> 8) as u8 as char, (packed & 0xff) as u8 as char]
                    .iter()
                    .collect::<String>();
                let code = obs2code(label.trim());
                let dst = match mrtk_io::sigplan::code2freq_num(code) {
                    1 => 0usize,
                    2 => 1,
                    5 => 2,
                    _ => continue,
                };
                out.code[dst] = code;
                out.l[dst] = o.l[slot];
                out.p[dst] = o.p[slot];
                out.snr[dst] = o.snr[slot];
                out.lli[dst] = o.lli[slot];
            }
            out
        }

        let nav = mrtk_io::rinex_nav::read_rinex_nav(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/sept_2019239.nav"
        )))
        .unwrap();
        let rinex = mrtk_io::rinex_obs::read_rinex_obs(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/0627239Q.obs"
        )))
        .unwrap();
        let abs = |tow: f64| Gtime::gpst(2068, tow).sec as f64;
        let obs_at = |tow: f64| {
            let time = Gtime::gpst(2068, tow);
            rinex
                .iter()
                .filter(|o| o.time.sec == time.sec && o.sat == 26)
                .map(rinex_meas)
                .collect::<Vec<_>>()
        };
        let make_corr = |orbit_tow: f64, clock_tow: f64, c0: f64| {
            let mut corr = ClasCorr::default();
            let isat = 25usize;
            corr.iode[isat] = 44;
            corr.prn[isat][0] = 26;
            corr.prn[isat][1] = 26;
            corr.udi[isat][0] = 30.0;
            corr.udi[isat][1] = 5.0;
            corr.iod[isat][0] = 1;
            corr.iod[isat][1] = 1;
            corr.time[isat][0] = abs(orbit_tow);
            corr.time[isat][1] = abs(clock_tow);
            corr.time[isat][4] = abs(230430.0);
            corr.time[isat][5] = abs(230430.0);
            corr.c0[isat] = c0;
            corr.smode[isat][0] = 1;
            corr.cbias[isat][0] = 0.02;
            corr.pbias[isat][0] = 0.03;
            corr.zwd[0].pos = [35.0, 140.0, 70.0];
            corr.zwd[0].data = Some(ZwdData {
                time_gps_s: abs(230440.0),
                valid: 1,
                zwd: 0.1,
                ztd: 2.3,
                quality: 1.0,
                rms: 0.01,
            });
            corr.stec[0].data.push(StecData {
                flag: 1,
                time_gps_s: abs(230440.0),
                sat: 26,
                slip: 0,
                iono: 0.5,
                rate: 0.0,
                rms: 0.01,
                quality: 1.0,
            });
            corr
        };
        let mut grid = ClasGrid {
            network: 1,
            num: 1,
            ..Default::default()
        };
        grid.index[0] = 0;
        grid.weight[0] = 1.0;
        let mut plan = SigPlan::default_layout();
        mrtk_io::sigplan::apply_claslib_ppprtk_obsdef(&mut plan);
        let rr = [-3957240.1233, 3310370.8778, 3737527.7041];

        // upstream SSRAPC validity is evaluated at the signal transmission
        // epoch inside satposs(), not at the observation epoch. At the 60 s
        // boundary a correction that is valid for the observation epoch is
        // already stale at the ~70 ms earlier transmission epoch, so the
        // satellite must be excluded before residual formation.
        let mut boundary_asm = MeasAssembler::default();
        let mut corr_boundary = make_corr(230519.0, 230519.0, 0.10);
        corr_boundary.time[25][0] += 0.95;
        corr_boundary.time[25][1] += 0.95;
        corr_boundary.time[25][4] = corr_boundary.time[25][0];
        corr_boundary.time[25][5] = corr_boundary.time[25][0];
        corr_boundary.stec[0].data[0].time_gps_s = corr_boundary.time[25][0];
        let ep_boundary = obs_at(230460.0);
        assert!(
            boundary_asm
                .assemble_epoch(
                    &ep_boundary,
                    &corr_boundary,
                    &grid,
                    &nav,
                    &plan,
                    rr,
                    0.0,
                    &super::TideCfg::default(),
                    [0; 13],
                    None,
                    None,
                    None,
                    2,
                )
                .is_none(),
            "SSR correction age must be evaluated at transmission time"
        );

        let run_lane = |skip_adjust: bool| {
            let mut asm = MeasAssembler::default();
            let mut posopt = [0; 13];
            posopt[9] = i32::from(skip_adjust);
            let mut corr = make_corr(230430.0, 230455.0, 0.10);
            let ep1 = obs_at(230455.0);
            assert_eq!(ep1.len(), 1);
            assert!(
                asm.assemble_epoch(
                    &ep1,
                    &corr,
                    &grid,
                    &nav,
                    &plan,
                    rr,
                    0.0,
                    &super::TideCfg::default(),
                    posopt,
                    None,
                    None,
                    None,
                    2,
                )
                .is_some(),
                "25 s boundary epoch assembles"
            );
            corr.time[25][0] = abs(230460.0);
            corr.time[25][1] = abs(230460.0);
            corr.c0[25] = 0.20;
            let ep2 = obs_at(230460.0);
            assert_eq!(ep2.len(), 1);
            let epoch = asm
                .assemble_epoch(
                    &ep2,
                    &corr,
                    &grid,
                    &nav,
                    &plan,
                    rr,
                    0.0,
                    &super::TideCfg::default(),
                    posopt,
                    None,
                    None,
                    None,
                    2,
                )
                .expect("hop-close epoch assembles");
            (epoch, asm)
        };

        let (enabled_epoch, enabled_asm) = run_lane(false);
        let (disabled_epoch, mut disabled_asm) = run_lane(true);
        let sc = enabled_asm.sis[0][25];
        assert_eq!(sc.currtow, 230460.0);
        assert_eq!(sc.previode, 44, "same-IODE hop: no adjust_r_dts branch");
        let enabled = enabled_epoch
            .reasm
            .iter()
            .find(|r| r.sat == 26)
            .expect("enabled sat26");
        let disabled = disabled_epoch
            .reasm
            .iter()
            .find(|r| r.sat == 26)
            .expect("disabled sat26");
        let want_delta = -sc.currsis;
        assert!(sc.currsis.abs() > 1e-6, "active nonzero currsis");
        assert!(
            (enabled.cpc[0] - disabled.cpc[0] - want_delta).abs() < 1e-9,
            "cpc delta {} want {want_delta}",
            enabled.cpc[0] - disabled.cpc[0]
        );
        assert!(
            (enabled.prc[0] - disabled.prc[0] - want_delta).abs() < 1e-9,
            "prc delta {} want {want_delta}",
            enabled.prc[0] - disabled.prc[0]
        );

        // upstream zdres repair integration: hold the measurement epoch and
        // orbit/clock generation fixed, advance only the phase-bias generation
        // by 25 s, and jump the L1 phase bias by exactly 100 wavelengths. The
        // first assembly emits -100 cycles; repeating the same generation is
        // one-shot and emits no further repair.
        let mut corr_jump = make_corr(230460.0, 230460.0, 0.20);
        corr_jump.time[25][4] = abs(230455.0);
        corr_jump.time[25][5] = abs(230455.0);
        corr_jump.stec[0].data[0].time_gps_s = abs(230455.0);
        let lam1 = super::sat_lambda(1, 0, ' ', 0, Some(&plan));
        corr_jump.pbias[25][0] += 100.0 * lam1;
        let ep2 = obs_at(230460.0);
        let mut posopt = [0; 13];
        posopt[9] = 1;
        let jumped = disabled_asm
            .assemble_epoch(
                &ep2,
                &corr_jump,
                &grid,
                &nav,
                &plan,
                rr,
                0.0,
                &super::TideCfg::default(),
                posopt,
                None,
                None,
                None,
                2,
            )
            .expect("phase-bias jump epoch assembles");
        let pbias = &jumped
            .obs
            .iter()
            .find(|o| o.sat == 26)
            .expect("jumped sat26")
            .pbias_slip;
        assert_eq!(
            pbias[0], -100.0,
            "positive +100cy key jump repairs negative"
        );
        let repeated = disabled_asm
            .assemble_epoch(
                &ep2,
                &corr_jump,
                &grid,
                &nav,
                &plan,
                rr,
                0.0,
                &super::TideCfg::default(),
                posopt,
                None,
                None,
                None,
                2,
            )
            .expect("same phase-bias generation reassembles");
        let pbias = &repeated
            .obs
            .iter()
            .find(|o| o.sat == 26)
            .expect("repeated sat26")
            .pbias_slip;
        assert_eq!(
            pbias[0], 0.0,
            "repair is one-shot per phase-bias generation"
        );

        // upstream prtk_ctx cpc/pt0 history is channel-indexed. Seed channel 1
        // with the pre-jump generation, then prove its ±100-cycle detection and
        // one-shot consumption evolve independently of channel 0.
        let mut corr_ch1_base = corr_jump.clone();
        corr_ch1_base.pbias[25][0] -= 100.0 * lam1;
        corr_ch1_base.time[25][4] = abs(230430.0);
        corr_ch1_base.time[25][5] = abs(230430.0);
        corr_ch1_base.stec[0].data[0].time_gps_s = abs(230430.0);
        assert!(
            disabled_asm
                .assemble_epoch_ch(
                    1,
                    &ep2,
                    &corr_ch1_base,
                    &grid,
                    &nav,
                    &plan,
                    rr,
                    0.0,
                    &super::TideCfg::default(),
                    posopt,
                    None,
                    None,
                    None,
                    2,
                )
                .is_some(),
            "channel 1 pre-jump generation assembles"
        );
        let jumped_ch1 = disabled_asm
            .assemble_epoch_ch(
                1,
                &ep2,
                &corr_jump,
                &grid,
                &nav,
                &plan,
                rr,
                0.0,
                &super::TideCfg::default(),
                posopt,
                None,
                None,
                None,
                2,
            )
            .expect("channel 1 phase-bias jump epoch assembles");
        let pbias = &jumped_ch1
            .obs
            .iter()
            .find(|o| o.sat == 26)
            .expect("channel 1 jumped sat26")
            .pbias_slip;
        assert_eq!(pbias[0], -100.0, "channel-local history detects jump");
        let repeated_ch1 = disabled_asm
            .assemble_epoch_ch(
                1,
                &ep2,
                &corr_jump,
                &grid,
                &nav,
                &plan,
                rr,
                0.0,
                &super::TideCfg::default(),
                posopt,
                None,
                None,
                None,
                2,
            )
            .expect("channel 1 same generation reassembles");
        let pbias = &repeated_ch1
            .obs
            .iter()
            .find(|o| o.sat == 26)
            .expect("channel 1 repeated sat26")
            .pbias_slip;
        assert_eq!(pbias[0], 0.0, "channel 1 consumes its own repair");
        let repeated_ch0 = disabled_asm
            .assemble_epoch(
                &ep2,
                &corr_jump,
                &grid,
                &nav,
                &plan,
                rr,
                0.0,
                &super::TideCfg::default(),
                posopt,
                None,
                None,
                None,
                2,
            )
            .expect("channel 0 history remains independent");
        let pbias = &repeated_ch0
            .obs
            .iter()
            .find(|o| o.sat == 26)
            .expect("channel 0 repeated sat26")
            .pbias_slip;
        assert_eq!(pbias[0], 0.0, "channel 1 use does not re-arm channel 0");

        // upstream filreset: even if the same +100cy generation jump occurs,
        // a correction-facility change re-anchors continuity and suppresses
        // cross-facility repair.
        let mut corr_facility = corr_jump.clone();
        corr_facility.facility = 1;
        corr_facility.time[25][4] = abs(230460.0);
        corr_facility.time[25][5] = abs(230460.0);
        corr_facility.stec[0].data[0].time_gps_s = abs(230460.0);
        corr_facility.pbias[25][0] += 100.0 * lam1;
        let facility_epoch = disabled_asm
            .assemble_epoch(
                &ep2,
                &corr_facility,
                &grid,
                &nav,
                &plan,
                rr,
                0.0,
                &super::TideCfg::default(),
                posopt,
                None,
                None,
                None,
                2,
            )
            .expect("facility-change epoch assembles");
        let pbias = &facility_epoch
            .obs
            .iter()
            .find(|o| o.sat == 26)
            .expect("facility-change sat26")
            .pbias_slip;
        assert_eq!(pbias[0], 0.0, "no repair across a facility change");

        // upstream zdres computes corrections and commits CPC continuity for
        // every opt.nf slot before selfreqpair excludes inactive slots from
        // residuals. POSL1 therefore must not skip the secondary-slot key.
        let mut posl1_asm = MeasAssembler::default();
        let mut corr_posl1 = make_corr(230460.0, 230460.0, 0.20);
        corr_posl1.smode[25][1] = 20;
        corr_posl1.cbias[25][1] = 0.04;
        corr_posl1.pbias[25][1] = 0.05;
        let mut posl1_opt = [0; 13];
        posl1_opt[9] = 1;
        posl1_opt[10] = 1;
        let posl1_epoch = posl1_asm
            .assemble_epoch(
                &ep2,
                &corr_posl1,
                &grid,
                &nav,
                &plan,
                rr,
                0.0,
                &super::TideCfg::default(),
                posl1_opt,
                None,
                None,
                None,
                2,
            )
            .expect("POSL1 epoch assembles");
        let posl1_sat = posl1_epoch
            .reasm
            .iter()
            .find(|r| r.sat == 26)
            .expect("POSL1 sat26 reassembly");
        let posl1_dd = posl1_epoch
            .obs
            .iter()
            .find(|o| o.sat == 26)
            .expect("POSL1 sat26 residuals");
        assert_eq!(posl1_dd.y.len(), 4, "nf=2 residual rows are compacted");
        assert_ne!(posl1_dd.y[0], 0.0, "active L1 phase row");
        assert_eq!(posl1_dd.y[1], 0.0, "POSL1 excludes secondary phase row");
        assert_ne!(
            posl1_dd.y[2], 0.0,
            "active L1 code row uses compact index nf"
        );
        assert_eq!(posl1_dd.y[3], 0.0, "POSL1 excludes secondary code row");
        assert_ne!(
            posl1_sat.cpc[1], 0.0,
            "inactive secondary correction is still assembled"
        );
        let key = posl1_sat.pbias_orb_clk.0 - posl1_sat.pbias_orb_clk.1 + posl1_sat.cpc[1];
        assert_eq!(
            posl1_asm.pbias_cont[0].lock().unwrap().cpc[1][25],
            key,
            "upstream commits CPC continuity even when selfreqpair excludes the slot"
        );

        /* fidelity: clas_osr_zdres #479 — the CLAS SNR gate runs after
        correction/CPC continuity is assembled but before raw measurements are
        added. A masked secondary slot therefore loses both residual rows and
        its ssat code while correction continuity still commits. */
        let mut snr_asm = MeasAssembler::default();
        snr_asm.snrmask.ena[0] = true;
        snr_asm.snrmask.mask[1] = [40.0; 9];
        let mut snr_opt = [0; 13];
        snr_opt[9] = 1;
        let snr_epoch = snr_asm
            .assemble_epoch(
                &ep2,
                &corr_posl1,
                &grid,
                &nav,
                &plan,
                rr,
                0.0,
                &super::TideCfg::default(),
                snr_opt,
                None,
                None,
                None,
                2,
            )
            .expect("SNR-masked epoch assembles");
        let snr_dd = snr_epoch
            .obs
            .iter()
            .find(|o| o.sat == 26)
            .expect("SNR-masked sat26 residuals");
        let snr_sat = snr_epoch
            .reasm
            .iter()
            .find(|r| r.sat == 26)
            .expect("SNR-masked sat26 reassembly");
        assert_ne!(snr_dd.y[0], 0.0, "unmasked L1 phase row remains");
        assert_eq!(snr_dd.y[1], 0.0, "masked L2 phase row is zero");
        assert_ne!(snr_dd.y[2], 0.0, "unmasked L1 code row remains");
        assert_eq!(snr_dd.y[3], 0.0, "masked L2 code row is zero");
        assert_eq!(snr_dd.code[1], 0, "masked slot records no zdres code");
        assert_ne!(
            snr_sat.cpc[1], 0.0,
            "correction assembly is not rolled back by the SNR gate"
        );
        let key = snr_sat.pbias_orb_clk.0 - snr_sat.pbias_orb_clk.1 + snr_sat.cpc[1];
        assert_eq!(
            snr_asm.pbias_cont[0].lock().unwrap().cpc[1][25],
            key,
            "CPC continuity commits even when the slot is SNR-masked"
        );
    }

    #[test]
    fn tidecorr_mode_masks_match_upstream_switch() {
        assert_eq!(tideopt_mask(1), 1, "solid only");
        assert_eq!(tideopt_mask(2), 7, "solid+station otl+pole");
        assert_eq!(tideopt_mask(3), 5, "solid+clas-grid otl+pole");
        assert_eq!(tideopt_mask(-1), 1, "upstream else arm is solid only");
        assert_eq!(tideopt_mask(4), 1, "upstream else arm is solid only");
    }
    #[test]
    fn l2c_shift_applies_only_to_l2c_codes() {
        let mut l3 = [10.0, 20.0, 30.0, 0.0, 0.0];
        let mut codes = [0; NF];
        codes[1] = mrtk_io::sigplan::obs2code("2X") as i32;
        apply_l2c_shift(&mut l3, &codes, -0.25);
        assert_eq!(l3[1], 19.75);
        codes[1] = mrtk_io::sigplan::obs2code("2W") as i32;
        apply_l2c_shift(&mut l3, &codes, -0.25);
        assert_eq!(l3[1], 19.75);
    }
}
