//! engine state + per-epoch orchestration.
//!
//! fidelity: mrtk_ppp_rtk.c ppp_rtk_pos — the per-epoch filter cycle:
//! time update → correction retrieval → satellite positions → measurement
//! update (niter × MAXREF nested refinement with two-stage filtering) →
//! ambiguity resolution → solution write. CLAS-facing integration points
//! (bank retrieval, grid selection, zdres correction) are wired through the
//! mrtk-clas crate.

use crate::state::{StateLayout, MAXSAT};

pub const SOLQ_NONE: i32 = 0;
pub const SOLQ_FIX: i32 = 1;
pub const SOLQ_FLOAT: i32 = 2;
pub const SOLQ_SINGLE: i32 = 5;
/// reference-satellite refinement depth (fidelity: MAXREF)
pub const MAXREF: usize = 2;
/// correction gap bridging window (s)
pub const CLAS_GAP_BRIDGE: f64 = 5.0;

/// solution outcome of one epoch
#[derive(Clone)]
pub struct Solution {
    pub stat: i32,
    pub rr: [f64; 6],
    pub qr: [f64; 6],
    pub ratio: f64,
    pub ns: usize,
    pub age: f64,
    pub refid: i32,
}

/// engine persistent state — the rtk_t equivalent for the PPP-RTK lane
#[derive(Clone)]
pub struct PppRtkEngine {
    pub chisq: f64,
    /// postfit chi-square from the linear-model identity v_post = v - H·dx
    /// (upstream TRD-pass approximation) — 0 until first update
    pub postfit_chi: f64,
    /// satellites rejected in the last epoch residual test (sat-1, freq) —
    /// harness iterative-rejection-ring input
    pub last_rejected: Vec<(usize, usize)>,
    /// persistent geometry-free slip-detection memory across epochs —
    /// fidelity: upstream keeps gf in ssat; recreating it empty each epoch
    /// flags every satellite as slipping and perpetually resets the biases
    pub gf_mem: Vec<[f64; 2]>,
    pub layout: StateLayout,
    pub x: Vec<f64>,
    pub p: Vec<f64>,
    pub q: Vec<f64>,
    pub xa: Vec<f64>,
    pub pa: Vec<f64>,
    /// row width of the last validated fixed-solution covariance in `pa`
    /// (upstream rtk->na after resamb_LAMBDA); zero until a fix validates
    pub na_ar: usize,
    /// time since last update
    pub tt: f64,
    /// rover epoch of the last accepted measurement update (GPS seconds;
    /// upstream prtk_ctx.tupd). Zero before the first update or after a hard reset.
    pub tupd_gps_s: f64,
    /// per-satellite tracking state
    pub ssat: Vec<crate::resamb::SsatAr>,
    pub sol: Solution,
    /// whether the current epoch reached the upstream measurement-update
    /// epilogue that rewrites rtk->sol.ns. Reset at every epoch entry.
    sol_ns_written: bool,
    /// whether the current epoch reached the upstream final solution-write
    /// epilogue before any failure reset. Reset at every epoch entry.
    sol_position_written: bool,
    /// float-persistence counter (fidelity: prtk_ctx.float_count)
    pub float_count: usize,
    /// suppress phase-bias reset reporting for the single udbias pass after a
    /// floatcnt mass reset (fidelity: prtk_ctx.floatcnt_reset)
    floatcnt_reset: bool,
    /// rotating partial-AR exclusion state — the last satellite excluded by
    /// the rotation (fidelity: rtk_t.excsat in manage_amb_LAMBDA)
    pub excsat: i32,
    pub prev_time: f64,
    /// per-satellite first-valid time of continuous DD-pair presence (gps s) —
    /// experiment infrastructure for the correction-maturity gate (CORRMAT_T)
    pub corr_since: Vec<f64>,
    /// upstream prtk_ctx.discnt[ch][sat][f]: packed network/global CLAS phase
    /// discontinuity counters already consumed by this filter lifecycle.
    pub discnt: [[[u8; 3]; MAXSAT]; 2],
    /// upstream prtk_ctx.use_ch flattened as [frequency][satellite]: -1 unused,
    /// 0/1 correction channel, 2 reference satellite. The static upstream context
    /// starts zeroed; the first ddres pass copies that zeroed state before filling
    /// the current pass with -1, an observable first-epoch quirk. Mutated by every
    /// merge-mode ddres pass, including validation passes and failed MAXREF attempts.
    use_ch: Vec<i32>,
    /// upstream prtk_ctx.refsat2 flattened as [system group][frequency/code slot].
    /// Unlike use_ch, stale entries persist when no reference is found.
    refsat2: Vec<i32>,
}

impl PppRtkEngine {
    pub fn new(nf: usize, iono_est: bool, trop_est: i32) -> Self {
        Self::new_dyn(nf, false, iono_est, trop_est)
    }

    /// fidelity: upstream claslib lane runs kinematic (dynamics=true in
    /// rtkrcv.toml) — velocity states inflate the position covariance each
    /// epoch so the large-variance reset re-anchors positions to the per-epoch
    /// SPP seed; the static lane is kept for the reference/experiment path
    pub fn new_dyn(nf: usize, dynamics: bool, iono_est: bool, trop_est: i32) -> Self {
        let layout = StateLayout::new(nf, dynamics, iono_est, trop_est);
        let nx = layout.nx();
        Self {
            chisq: 0.0,
            postfit_chi: 0.0,
            last_rejected: Vec::new(),
            gf_mem: vec![[0.0; 2]; 300],
            layout,
            x: vec![0.0; nx],
            p: vec![0.0; nx * nx],
            q: vec![0.0; nx * nx],
            xa: vec![0.0; nx],
            pa: vec![0.0; nx * nx],
            na_ar: 0,
            tt: 0.0,
            tupd_gps_s: 0.0,
            ssat: (0..300)
                .map(|_| crate::resamb::SsatAr {
                    vs: false,
                    az: 0.0,
                    sys: 0,
                    lock: vec![0; nf.max(3)],
                    slip: vec![0; nf.max(3)],
                    pbreset: vec![false; nf.max(3)],
                    vsat: vec![false; nf.max(3)],
                    el: 0.0,
                    fix: vec![0; nf.max(2)],
                    resp: vec![0.0; nf.max(3)],
                    resc: vec![0.0; nf.max(3)],
                    snr: vec![0; nf.max(3)],
                    slipc: vec![0; nf.max(3)],
                    rejc: vec![0; nf.max(3)],
                    code: vec![0; nf.max(3)],
                    outc: vec![0u32; nf.max(3)],
                })
                .collect(),
            sol: Solution {
                stat: SOLQ_NONE,
                rr: [0.0; 6],
                qr: [0.0; 6],
                ratio: 0.0,
                ns: 0,
                age: 0.0,
                refid: 0,
            },
            sol_ns_written: false,
            sol_position_written: false,
            float_count: 0,
            floatcnt_reset: false,
            excsat: 0,
            corr_since: vec![0.0; 300],
            discnt: [[[0; 3]; MAXSAT]; 2],
            use_ch: vec![0; 3 * (MAXSAT + 1)],
            refsat2: vec![0; 6 * 3 * 2],
            prev_time: 0.0,
        }
    }

    pub fn sol_ns_from_measurement_update(&self) -> Option<usize> {
        self.sol_ns_written.then_some(self.sol.ns)
    }

    pub fn sol_position_written(&self) -> bool {
        self.sol_position_written
    }
}

use crate::ddres::{
    ddres_multi_channel, ddres_single_channel, DdresObs, DdresOpt, MultiChannelInput,
};
use crate::filter::filter2_update;
use crate::resamb::{ddmat, resamb_assemble, resamb_validate};
use crate::udstate::{
    set_init_pb, udbias, udion, udpos, udtrop, SsatBias, UdbiasParams, UdionParams,
};

/// per-epoch inputs the caller (integration layer) must resolve
/// geometric reassembly closure: maps an updated receiver position and the
/// epoch's current pbreset/slip state to freshly assembled measurements
pub type ReassembleFn<'a> = &'a dyn Fn(&[f64; 3], &[crate::resamb::SsatAr]) -> Vec<DdresObs>;
/// multi-channel variant returning each correction channel's assembled lane in channel order
pub type ReassembleMultiFn<'a> =
    &'a dyn Fn(&[f64; 3], &[crate::resamb::SsatAr]) -> Vec<Vec<DdresObs>>;

/// per-epoch upstream l6mrg inputs kept outside `EpochInput` so the validated
/// single-channel lane remains source-compatible.
pub struct MergeEpochInput<'a> {
    pub obs_ch: Vec<Vec<DdresObs>>,
    pub tropmapf_base_ch: Vec<Vec<f64>>,
    /// upstream raw rover observation order shared by both zdres lanes
    pub rover_order: Vec<i32>,
    /// upstream prcopt.l6mrg: 1 priority channel, 2 balanced channel
    pub mode: i32,
    pub same_facility: bool,
    pub reassemble: Option<ReassembleMultiFn<'a>>,
}

pub struct EpochInput<'a> {
    pub adaptive_iono: bool,
    pub forgetion: f64,
    pub afgainion: f64,
    pub elmaskhold: f64,
    pub varholdamb: f64,
    pub partial_ar: bool,
    pub dynamics: bool,
    pub time_gps_s: f64,
    /// single-solution position seed (SPP) for initialization
    pub sol_rr: [f64; 6],
    pub obs: Vec<DdresObs>,
    /// (sat, cp, pr, lam) per frequency slot for udbias
    pub bias_obs: Vec<Vec<(i32, f64, f64, f64)>>,
    pub slip_obs: Vec<crate::detslp::SlipObs>,
    pub tropmapf_base: Vec<f64>,
    /// upstream prcopt posopt. The frequency-pair entries [10] and [12] are
    /// consumed by udion before corrected measurements exist.
    pub posopt: [i32; 13],
    pub ddopt: DdresOpt,
    pub varerr: &'a dyn Fn(i32, f64, i32, i32) -> f64,
    pub udion_params: UdionParams,
    pub udbias_params: UdbiasParams,
    pub std2_trop: f64,
    pub prn2_trop: f64,
    pub trop_estg: bool,
    pub stats_tconstiono: f64,
    pub thresslip: f64,
    pub elmaskar: f64,
    pub glomodear: i32,
    pub qzsmodear: i32,
    pub thresar: f64,
    /// fidelity: upstream rtk->opt.alphaar — significance-level row of the
    /// F-test qf table (claslib base conf alpha="10%" → row 4; the alpha
    /// variant alpha="0.1%" → row 0). thres=qf[alphaar][nb-1]
    pub alphaar: usize,
    /// post-fix validation chi threshold (upstream maxinno_ext[4] default 5.0)
    pub thres_fix: f64,
    pub posvar_ar_gate: f64,
    pub maxinno: f64,
    /// upstream pos2-rejionno1..5; [0..2] drive individual/dispersive/
    /// non-dispersive rejection, [4] is surfaced separately as thres_fix.
    pub maxinno_ext: [f64; 5],
    pub minamb: usize,
    /// correction-maturity emulation in seconds. Batch harnesses that preload
    /// future corrections use this to approximate upstream rotation maturity;
    /// causal realtime input must pass 0 because arrival scheduling itself is
    /// the maturity mechanism.
    pub corrmat_t: f64,
    /// upstream misc-floatcnt: maximum consecutive FLOAT epochs before the
    /// filter state vector is reset at the start of the next epoch (0=off)
    pub floatcnt: i32,
    /// upstream misc-maxobsloss in seconds; zero selects the upstream 300 s
    /// default rather than disabling the observation-gap reset.
    pub maxobsloss_s: f64,
    /// upstream SND-pass reassembly: rebuild measurement residuals with the
    /// post-update receiver position (fidelity: zdres recompute on xp). The
    /// callback captures the harness correction context; geometric terms
    /// (range/los/azel) are recomputed exactly
    pub reassemble: Option<ReassembleFn<'a>>,
}

/// one epoch of the PPP-RTK filter — time update, measurement update, AR.
/// fidelity: ppp_rtk_pos core flow. The same machinery backs the validated
/// single-channel lane and the multi-channel l6mrg measurement-merge lane.
/// fixed-solution validation chi-square — upstream TRD-pass approximation:
/// posterior residuals v_post = v - H·(x_upd - x_pre), then adjusted for the
/// fixed state xa: v_fix = v_post - H·(xa - x_upd), normalized by the posterior
/// innovation-covariance diagonal over carrier rows only
#[allow(clippy::too_many_arguments)]
fn postfix_chi_sq(
    v_acc: &[f64],
    h_acc: &[f64],
    r_post: &[f64],
    p_post: &[f64],
    ssat: &[crate::resamb::SsatAr],
    vflg: &[u32],
    iv: &[usize],
    xa: &[f64],
    x_upd: &[f64],
    x_pre: &[f64],
    nx: usize,
    kacc: usize,
    np: usize,
) -> f64 {
    let mut vv = 0.0;
    let mut cnt = 0usize;
    for row in 0..kacc {
        let fl = if row < iv.len() && iv[row] < vflg.len() {
            vflg[iv[row]]
        } else {
            0
        };
        let ty = (fl >> 4) & 0xF;
        if ty != 0 {
            continue;
        }
        // fidelity: residual_test ignores carrier rows whose satellite/frequency
        // is not valid in the current AR set. PAR temporarily clears vsat for
        // the excluded satellite; including those rows here overstates chi and
        // rejects exactly the valid reduced-ambiguity fixes upstream accepts.
        let sat2 = ((fl >> 8) & 0xFF) as usize;
        let freq = (fl & 0xF) as usize;
        if sat2 == 0
            || sat2 > ssat.len()
            || !ssat[sat2 - 1].vsat.get(freq).copied().unwrap_or(false)
        {
            continue;
        }
        let mut vf = v_acc.get(row).copied().unwrap_or(0.0);
        for c in 0..nx {
            let d = x_upd.get(c).copied().unwrap_or(0.0) - x_pre.get(c).copied().unwrap_or(0.0);
            if d != 0.0 {
                vf -= h_acc.get(c + row * nx).copied().unwrap_or(0.0) * d;
            }
            let dxa = xa.get(c).copied().unwrap_or(0.0) - x_upd.get(c).copied().unwrap_or(0.0);
            if dxa != 0.0 {
                vf -= h_acc.get(c + row * nx).copied().unwrap_or(0.0) * dxa;
            }
        }
        // fidelity: post-fix residual_test recomputes its innovation covariance
        // from the POSTERIOR float covariance Pp (filter2(..., flg=2) receives
        // xp/Pp as its state inputs). Using the prefit Q inflates the diagonal
        // and makes false integer candidates look consistent.
        let hidx: Vec<usize> = (0..nx)
            .filter(|&c| h_acc.get(c + row * nx).copied().unwrap_or(0.0) != 0.0)
            .collect();
        let mut q = 0.0;
        for &i in &hidx {
            let hi = h_acc[i + row * nx];
            for &j in &hidx {
                q += hi * p_post.get(i + j * nx).copied().unwrap_or(0.0) * h_acc[j + row * nx];
            }
        }
        let rrow = r_post.get(row + row * kacc).copied().unwrap_or(1.0);
        q = (q + rrow).max(1e-6);
        vv += vf * vf / q;
        cnt += 1;
    }
    if cnt > np {
        vv / crate::state::CHISQR[(cnt - np - 1).min(crate::state::CHISQR.len() - 1)]
    } else {
        0.0
    }
}

fn innovation_covariance(
    x: &[f64],
    h: &[f64],
    p: &[f64],
    r: &[f64],
    nx: usize,
    m: usize,
) -> Vec<f64> {
    // fidelity: filter2 compacts to active states before forming Q=H'PH+R.
    // Zero-valued but finite-covariance iono/bias states must not inflate the
    // residual gates or dilute the validation chi-square.
    let mut ix = Vec::new();
    for i in 0..nx {
        if x[i] != 0.0 && p[i + i * nx] > 0.0 {
            ix.push(i);
        }
    }
    let nc = ix.len();
    let mut pc = vec![0.0f64; nc * nc];
    let mut hc = vec![0.0f64; nc * m];
    for (a, &ia) in ix.iter().enumerate() {
        for (b, &ib) in ix.iter().enumerate() {
            pc[a + b * nc] = p[ia + ib * nx];
        }
        for col in 0..m {
            hc[a + col * nc] = h[ia + col * nx];
        }
    }
    let mut q = vec![0.0f64; m * m];
    for a in 0..m {
        for b in 0..m {
            let mut s2 = 0.0;
            for i2 in 0..nc {
                if hc[i2 + a * nc] == 0.0 {
                    continue;
                }
                for j2 in 0..nc {
                    if hc[j2 + b * nc] != 0.0 {
                        s2 += hc[i2 + a * nc] * pc[i2 + j2 * nc] * hc[j2 + b * nc];
                    }
                }
            }
            q[a + b * m] = s2 + r[a + b * m];
        }
    }
    q
}

fn apply_rejection_status(
    eng: &mut PppRtkEngine,
    rejected_phase: &[(usize, usize)],
    dispersive_rej: &[(usize, usize)],
) {
    for &(si, fr) in rejected_phase {
        if si < eng.ssat.len() && fr < eng.ssat[si].vsat.len() {
            eng.ssat[si].vsat[fr] = false;
        }
    }
    for &(si, fr) in dispersive_rej {
        if si < eng.ssat.len() && fr < eng.ssat[si].rejc.len() {
            eng.ssat[si].rejc[fr] += 1;
        }
    }
}

fn apply_residual_test_status(eng: &mut PppRtkEngine, rt: &crate::filter::ResidTestOut) {
    apply_rejection_status(eng, &rt.rejected_phase, &rt.dispersive_rej);
}

fn commit_ddres_residual_status(
    ssat: &mut [crate::resamb::SsatAr],
    resp: &[(i32, usize, f64)],
    resc: &[(i32, usize, f64)],
) {
    /* fidelity: ddres clears every resp/resc slot at entry and writes only the
     * member-satellite residuals formed by that pass. A later SND/TRD pass
     * therefore replaces, rather than accumulates with, the prior pass. */
    for ss in ssat.iter_mut() {
        ss.resp.fill(0.0);
        ss.resc.fill(0.0);
    }
    for &(sat, f, v) in resp {
        if sat > 0 && (sat as usize) <= ssat.len() {
            let ss = &mut ssat[(sat - 1) as usize];
            if f < ss.resp.len() {
                ss.resp[f] = v;
            }
        }
    }
    for &(sat, f, v) in resc {
        if sat > 0 && (sat as usize) <= ssat.len() {
            let ss = &mut ssat[(sat - 1) as usize];
            if f < ss.resc.len() {
                ss.resc[f] = v;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn ddres_epoch_attempt(
    layout: &StateLayout,
    x: &[f64],
    obs_ch: &[Vec<DdresObs>],
    single_tropmapf_base: &[f64],
    merge_tropmapf_base: Option<&[Vec<f64>]>,
    ddopt: &DdresOpt,
    nx: usize,
    ref_exclude: &[(usize, usize, i32)],
    varerr: &dyn Fn(i32, f64, i32, i32) -> f64,
    rover_order: &[i32],
    merge_mode: i32,
    same_facility: bool,
) -> crate::ddres::DdresOut {
    if merge_mode != 0 && obs_ch.len() >= 2 {
        /* upstream zdres increments nvtmp by nf once for phase and once for
         * code for every assembled satellite, even when individual frequency
         * rows are invalid. Since nf is common to both channels, comparing the
         * assembled satellite counts is exactly the upstream nvtmp priority
         * comparison rather than an approximation. */
        let priority_ch = if obs_ch[0].len() >= obs_ch[1].len() {
            0
        } else {
            1
        };
        let fallback_trops;
        let trop_ch = match merge_tropmapf_base {
            Some(trops) if trops.len() >= obs_ch.len() => trops,
            _ => {
                fallback_trops = vec![Vec::new(); obs_ch.len()];
                fallback_trops.as_slice()
            }
        };
        let input = MultiChannelInput {
            obs: obs_ch,
            tropmapf_base: trop_ch,
            rover_order,
            merge_mode,
            same_facility,
            priority_ch,
        };
        ddres_multi_channel(layout, x, &input, ddopt, nx, ref_exclude, varerr)
    } else {
        ddres_single_channel(
            layout,
            x,
            &obs_ch[0],
            ddopt,
            nx,
            single_tropmapf_base,
            ref_exclude,
            varerr,
        )
    }
}

/// fidelity: upstream TRD-pass fixed-solution validation. Recompute nonlinear
/// DD residuals at the fixed state xa, keep the original H with the posterior
/// float covariance, and run the same residual_test chi accounting as filter2
/// stage 2. Returns the chi and carrier slots rejected by that validation.
struct PostfixChiResult {
    chi: f64,
    dimension_match: bool,
    rejected_phase: Vec<(usize, usize)>,
    formed_vsat: Vec<(i32, usize)>,
    use_ch: Vec<(usize, i32, usize)>,
    refs: Vec<(usize, usize, i32)>,
    resp: Vec<(i32, usize, f64)>,
    resc: Vec<(i32, usize, f64)>,
    dispersive_rej: Vec<(usize, usize)>,
}

type PostfixChiOut = Option<PostfixChiResult>;

#[allow(clippy::too_many_arguments)]
fn exact_postfix_chi(
    layout: &crate::state::StateLayout,
    xa: &[f64],
    reassemble: ReassembleFn,
    ddopt: &DdresOpt,
    tropmapf_base: &[f64],
    varerr: &dyn Fn(i32, f64, i32, i32) -> f64,
    h_orig: &[f64],
    x_float: &[f64],
    p_post: &[f64],
    base_vflg: &[u32],
    ssat: &[crate::resamb::SsatAr],
    maxinno: f64,
    maxinno_ext: [f64; 5],
    dynamics: bool,
) -> PostfixChiOut {
    let rr = [xa[0], xa[1], xa[2]];
    let obsfix = reassemble(&rr, ssat);
    let nx = layout.nx();
    let outfix = ddres_single_channel(layout, xa, &obsfix, ddopt, nx, tropmapf_base, &[], varerr);
    let nv = outfix.v.len();
    if nv != base_vflg.len() || outfix.vflg != base_vflg {
        return Some(PostfixChiResult {
            chi: f64::INFINITY,
            dimension_match: false,
            rejected_phase: Vec::new(),
            formed_vsat: Vec::new(),
            use_ch: Vec::new(),
            refs: Vec::new(),
            resp: outfix.resp.clone(),
            resc: outfix.resc.clone(),
            dispersive_rej: Vec::new(),
        });
    }
    let rfix = crate::ddres::ddcov(&outfix.nb, &outfix.ri, &outfix.rj, nv);
    let qfix = innovation_covariance(x_float, h_orig, p_post, &rfix, nx, nv);
    let rt = crate::filter::residual_test(
        &outfix.vflg,
        &outfix.v,
        &qfix,
        nv,
        maxinno,
        maxinno_ext,
        ddopt.nf,
        &crate::state::CHISQR,
        if dynamics { 9 } else { 3 },
        |sat, freq| {
            // fidelity: the post-fix zdres/ddres pass runs before this residual
            // test and marks every formed DD residual valid again in upstream's
            // rtk->ssat. Using the pre-pass ssat snapshot would wrongly skip
            // simple stage-1 outliers instead of re-evaluating their nonlinear
            // fixed-state residuals.
            outfix
                .vsat
                .iter()
                .any(|&(s, f)| s as usize == sat + 1 && f == freq)
        },
    );
    Some(PostfixChiResult {
        chi: rt.chisq,
        dimension_match: true,
        rejected_phase: rt.rejected_phase,
        formed_vsat: outfix.vsat.clone(),
        use_ch: Vec::new(),
        refs: Vec::new(),
        resp: outfix.resp.clone(),
        resc: outfix.resc.clone(),
        dispersive_rej: rt.dispersive_rej.clone(),
    })
}

/// multi-channel variant of `exact_postfix_chi`; the fixed-state nonlinear
/// reassembly keeps correction-channel ownership through the same merge rules.
#[allow(clippy::too_many_arguments)]
fn exact_postfix_chi_multi(
    layout: &crate::state::StateLayout,
    xa: &[f64],
    reassemble: ReassembleMultiFn,
    ddopt: &DdresOpt,
    tropmapf_base_ch: &[Vec<f64>],
    rover_order: &[i32],
    merge_mode: i32,
    same_facility: bool,
    varerr: &dyn Fn(i32, f64, i32, i32) -> f64,
    h_orig: &[f64],
    x_float: &[f64],
    p_post: &[f64],
    base_vflg: &[u32],
    ssat: &[crate::resamb::SsatAr],
    maxinno: f64,
    maxinno_ext: [f64; 5],
    dynamics: bool,
) -> PostfixChiOut {
    let rr = [xa[0], xa[1], xa[2]];
    let obsfix_ch = reassemble(&rr, ssat);
    if obsfix_ch.is_empty() {
        return None;
    }
    let nx = layout.nx();
    let outfix = ddres_epoch_attempt(
        layout,
        xa,
        &obsfix_ch,
        &[],
        Some(tropmapf_base_ch),
        ddopt,
        nx,
        &[],
        varerr,
        rover_order,
        merge_mode,
        same_facility,
    );
    let nv = outfix.v.len();
    if nv != base_vflg.len() || outfix.vflg != base_vflg {
        return Some(PostfixChiResult {
            chi: f64::INFINITY,
            dimension_match: false,
            rejected_phase: Vec::new(),
            formed_vsat: Vec::new(),
            use_ch: outfix.use_ch.clone(),
            refs: outfix.refs.clone(),
            resp: outfix.resp.clone(),
            resc: outfix.resc.clone(),
            dispersive_rej: Vec::new(),
        });
    }
    let rfix = crate::ddres::ddcov(&outfix.nb, &outfix.ri, &outfix.rj, nv);
    let qfix = innovation_covariance(x_float, h_orig, p_post, &rfix, nx, nv);
    let rt = crate::filter::residual_test(
        &outfix.vflg,
        &outfix.v,
        &qfix,
        nv,
        maxinno,
        maxinno_ext,
        ddopt.nf,
        &crate::state::CHISQR,
        if dynamics { 9 } else { 3 },
        |sat, freq| {
            outfix
                .vsat
                .iter()
                .any(|&(s, f)| s as usize == sat + 1 && f == freq)
        },
    );
    Some(PostfixChiResult {
        chi: rt.chisq,
        dimension_match: true,
        rejected_phase: rt.rejected_phase,
        formed_vsat: outfix.vsat.clone(),
        use_ch: outfix.use_ch.clone(),
        refs: outfix.refs.clone(),
        resp: outfix.resp.clone(),
        resc: outfix.resc.clone(),
        dispersive_rej: rt.dispersive_rej.clone(),
    })
}

/// fidelity: the observation-gap reset at the head of ppp_rtk_pos. `eng.tt`
/// must already hold the current epoch gap. This helper is separate so callers
/// can apply it before the upstream `regularly` early-return branch.
pub fn apply_maxobsloss_reset(eng: &mut PppRtkEngine, maxobsloss_s: f64) {
    let maxobsloss = if maxobsloss_s > 0.0 {
        maxobsloss_s
    } else {
        300.0
    };
    if eng.tt > maxobsloss {
        eng.x.fill(0.0);
        eng.tupd_gps_s = 0.0;
    }
}

pub fn ppp_rtk_time_update(eng: &mut PppRtkEngine, inp: &EpochInput) -> bool {
    let nx = eng.layout.nx();
    let tt = if eng.prev_time == 0.0 {
        0.0
    } else {
        inp.time_gps_s - eng.prev_time
    };
    eng.tt = tt;
    // fidelity: ppp_rtk_pos resets every state when the observation gap exceeds
    // misc-maxobsloss (or the upstream 300 s default when the option is zero).
    // Covariance is intentionally left alone here, matching the other mass
    // resets: the x==0 initialization paths rebuild it.
    apply_maxobsloss_reset(eng, inp.maxobsloss_s);
    // fidelity: upstream resilience watchdog — a persistent FLOAT filter is
    // reset before udstate. Only x is zeroed; covariance is rebuilt through
    // the x==0 initialization paths. tupd is cleared so the correction-gap
    // bridge does not span the reset.
    if inp.floatcnt > 0 && eng.float_count >= inp.floatcnt as usize {
        if inp.dynamics {
            eng.x.fill(0.0);
        } else {
            for v in eng.x.iter_mut().skip(3) {
                *v = 0.0;
            }
        }
        eng.float_count = 0;
        eng.floatcnt_reset = true;
        eng.tupd_gps_s = 0.0;
    }
    // fidelity: ppp_rtk_pos resets per-epoch measurement validity before the
    // time update; ddres then marks only satellites usable in this epoch. If
    // stale vsat bits persist, ddmat/PAR keep long-gone satellites in the AR
    // search and the exclusion lottery no longer matches upstream.
    for ss in eng.ssat.iter_mut() {
        ss.vsat.fill(false);
    }
    // ---- time update chain (fidelity: udstate_ppp order — pos/trop/bias/iono)
    let fresh = udpos(
        &mut eng.x,
        &mut eng.p,
        &eng.layout,
        &inp.sol_rr,
        tt.abs(),
        inp.dynamics,
        inp.stats_tconstiono,
    );
    if eng.layout.nt > 0 {
        udtrop(
            &mut eng.x,
            &mut eng.p,
            &eng.layout,
            nx,
            tt.abs(),
            inp.std2_trop,
            inp.prn2_trop,
            inp.trop_estg,
        );
    }
    // slip detection then bias update
    let nf = inp.ddopt.nf;
    let slips = crate::detslp::detslp(&inp.slip_obs, nf, inp.thresslip, &eng.gf_mem, 300);
    eng.gf_mem = slips.gf.clone();
    let mut ssat_bias: Vec<SsatBias> = eng
        .ssat
        .iter()
        .enumerate()
        .map(|(i, s)| SsatBias {
            outc: s.outc.clone(),
            lock: s.lock.clone(),
            slip: if slips.slip.len() > i {
                slips.slip[i].clone()
            } else {
                vec![0; nf]
            },
            pbreset: vec![false; nf],
        })
        .collect();
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240053.0).contains(&inp.time_gps_s) {
        eprintln!(
            "preud t={:.0} sat8 lock={:?}",
            inp.time_gps_s, eng.ssat[7].lock
        );
    }
    if std::env::var("XIBDBG").is_ok() {
        for f in 0..3usize {
            let ib = eng.layout.ib(68, f);
            eprintln!(
                "xib sat68 f{} x={:.3}",
                f,
                eng.x.get(ib).copied().unwrap_or(-999.0)
            );
        }
    }
    udbias(
        &mut eng.x,
        &mut eng.p,
        &eng.layout,
        nx,
        tt.abs(),
        nf,
        &inp.bias_obs,
        &mut ssat_bias,
        &inp.udbias_params,
    );
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240053.0).contains(&inp.time_gps_s) {
        eprintln!(
            "postud t={:.0} sat8 lock={:?}",
            inp.time_gps_s, ssat_bias[7].lock
        );
    }
    if eng.floatcnt_reset {
        for sb in ssat_bias.iter_mut() {
            sb.pbreset.fill(false);
        }
        eng.floatcnt_reset = false;
    }
    for (i, sb) in ssat_bias.iter().enumerate() {
        eng.ssat[i].lock = sb.lock.clone();
        eng.ssat[i].outc = sb.outc.clone();
        eng.ssat[i].slip = sb.slip.clone();
        eng.ssat[i].pbreset = sb.pbreset.clone();
    }
    if eng.layout.ni > 0 {
        let obs_sats: Vec<i32> = inp.obs.iter().map(|o| o.sat).collect();
        let els: Vec<f64> = eng.ssat.iter().map(|s| s.el).collect();
        // fidelity: udion resets on the outage counter of the actually selected
        // frequency pair. Inactive semantic slots (notably Galileo slot 1)
        // never clear their counters and must not participate.
        let mut outc_max: Vec<u32> = (0..300).map(|_| 0).collect();
        for o in &inp.obs {
            let si = (o.sat - 1) as usize;
            if si >= outc_max.len() {
                continue;
            }
            let mut active_max = 0u32;
            // fidelity: clas_osr_selfreqpair over the raw rover measurements.
            // Frequency zero always participates; an unselected secondary slot
            // must not keep the shared ionosphere state in permanent outage
            // reset. This is decisive for the CLAS L1+L5 signal plan, where
            // slot1 is physically absent.
            let slot = |f: usize, phase: bool| {
                inp.bias_obs
                    .get(f)
                    .and_then(|rows| rows.iter().find(|row| row.0 == o.sat))
                    .map(|row| if phase { row.1 != 0.0 } else { row.2 != 0.0 })
                    .unwrap_or(false)
            };
            let pairmask = crate::meas::pairmask_from_slots(
                o.sys as u32,
                &inp.posopt,
                slot(1, true),
                slot(1, false),
                slot(2, true),
                slot(2, false),
            ) as usize;
            for f in 0..nf {
                if f > 0 && (f & pairmask) == 0 {
                    continue;
                }
                active_max = active_max.max(
                    eng.ssat
                        .get(si)
                        .and_then(|ss| ss.outc.get(f))
                        .copied()
                        .unwrap_or(0),
                );
            }
            outc_max[si] = active_max;
        }
        udion(
            &mut eng.x,
            &mut eng.p,
            &mut eng.q,
            &eng.layout,
            nx,
            tt.abs(),
            &obs_sats,
            &els,
            &outc_max,
            &inp.udion_params,
        );
    }
    // fidelity: rtkpos recomputes tt every rover epoch even when correction
    // retrieval subsequently fails. Keep the epoch clock here so long correction
    // outages propagate as repeated 1 s updates rather than one large jump.
    eng.prev_time = inp.time_gps_s;
    fresh
}

fn add_pbias_detection(obs: &mut [DdresObs], detected: &[Vec<f64>]) {
    for (o, initial) in obs.iter_mut().zip(detected.iter()) {
        for (work, detected) in o.pbias_slip.iter_mut().zip(initial.iter()) {
            *work += detected;
        }
    }
}

fn merge_use_ch_index(f: usize, sat: i32) -> Option<usize> {
    if f < 3 && (1..=MAXSAT as i32).contains(&sat) {
        Some(f * (MAXSAT + 1) + sat as usize)
    } else {
        None
    }
}

fn merge_refsat_index(m: usize, f: usize) -> Option<usize> {
    if m < 6 && f < 6 {
        Some(m * 6 + f)
    } else {
        None
    }
}

/// Upstream use_ch/refsat2 bookkeeping plus the FST-pass set_init_pb side
/// effect. ddres itself forms residuals from the epoch's xp copy; set_init_pb
/// mutates rtk->x/P underneath that copy and filter2 subsequently starts from
/// the mutated rtk->x. Applying the ordered resets after residual formation but
/// before filter2 preserves that exact ownership split.
fn merge_use_ch_lifecycle(
    eng: &mut PppRtkEngine,
    inp: &EpochInput,
    out: &crate::ddres::DdresOut,
    same_facility: bool,
    apply_resets: bool,
) {
    if apply_resets && !same_facility {
        let pre_use_ch = eng.use_ch.clone();
        let pre_refsat2 = eng.refsat2.clone();
        for &(m, f, sati, satj, ch) in &out.merge_rows {
            let Some(ri) = merge_refsat_index(m, f) else {
                continue;
            };
            let Some(ui_ref) = merge_use_ch_index(f, sati) else {
                continue;
            };
            let Some(ui_member) = merge_use_ch_index(f, satj) else {
                continue;
            };
            let ch_i = ch as i32;
            let ref_changed = pre_refsat2[ri] != 0 && pre_refsat2[ri] != sati;
            if !((pre_use_ch[ui_ref] != ch_i && ref_changed) || pre_use_ch[ui_member] != ch_i) {
                continue;
            }
            let Some(obsf) = inp.bias_obs.get(f) else {
                continue;
            };
            let layout = eng.layout.clone();
            let nx = layout.nx();
            let mut locks: Vec<i32> = eng
                .ssat
                .iter()
                .map(|ss| ss.lock.get(f).copied().unwrap_or(0))
                .collect();
            let mut pbreset: Vec<bool> = eng
                .ssat
                .iter()
                .map(|ss| ss.pbreset.get(f).copied().unwrap_or(false))
                .collect();
            set_init_pb(
                &mut eng.x,
                &mut eng.p,
                &layout,
                nx,
                obsf,
                satj,
                f,
                inp.udbias_params.std0,
                inp.udbias_params.minlock,
                &mut locks,
                &mut pbreset,
            );
            for (ss, (&lock, &reset)) in eng.ssat.iter_mut().zip(locks.iter().zip(pbreset.iter())) {
                if f < ss.lock.len() {
                    ss.lock[f] = lock;
                }
                if f < ss.pbreset.len() {
                    ss.pbreset[f] = reset;
                }
            }
        }
    }

    update_merge_channel_bookkeeping(eng, &out.use_ch, &out.refs);
}

fn update_merge_channel_bookkeeping(
    eng: &mut PppRtkEngine,
    use_ch: &[(usize, i32, usize)],
    refs: &[(usize, usize, i32)],
) {
    eng.use_ch.fill(-1);
    for &(f, sat, ch) in use_ch {
        if let Some(i) = merge_use_ch_index(f, sat) {
            eng.use_ch[i] = ch as i32;
        }
    }
    for &(m, f, sat) in refs {
        if let Some(i) = merge_refsat_index(m, f) {
            eng.refsat2[i] = sat;
        }
    }
}

fn ppp_rtk_epoch_impl(
    eng: &mut PppRtkEngine,
    inp: &EpochInput,
    run_time_update: bool,
    merge: Option<&MergeEpochInput>,
) {
    eng.sol_ns_written = false;
    eng.sol_position_written = false;
    let nx = eng.layout.nx();
    let nf = inp.ddopt.nf;
    let fresh = if run_time_update {
        ppp_rtk_time_update(eng, inp)
    } else {
        false
    };
    if fresh && inp.obs.is_empty() {
        eng.sol.stat = SOLQ_NONE;
        return;
    }
    // fidelity: upstream ddmat reads lock/slip from rtk->ssat — decorate the
    // harness-supplied obs with the engine-side tracking state before residual
    // formation so the reference-satellite gates see real lock counts. Merge
    // input keeps each correction channel separate; the legacy lane is exactly
    // one channel.
    let merge_active = merge.is_some_and(|m| m.mode != 0 && m.obs_ch.len() >= 2);
    let mut obs_channels: Vec<Vec<DdresObs>> = if merge_active {
        merge.map(|m| m.obs_ch.clone()).unwrap_or_default()
    } else {
        vec![inp.obs.to_vec()]
    };
    for obs in obs_channels.iter_mut() {
        for o in obs.iter_mut() {
            let si = (o.sat - 1) as usize;
            if si < eng.ssat.len() {
                o.lock = eng.ssat[si].lock.clone();
                o.slip = eng.ssat[si].slip.clone();
                /* fidelity: clas_osr_zdres writes newly measured raw obscodes
                 * into shared rtk->ssat before ddres. Missing slots are not
                 * cleared, so merge current nonzero records into the persistent
                 * array and expose the resulting shared value to this pass. */
                if eng.ssat[si].code.len() < o.code.len() {
                    eng.ssat[si].code.resize(o.code.len(), 0);
                }
                for f in 0..o.code.len().min(eng.ssat[si].code.len()) {
                    if o.code[f] != 0 {
                        eng.ssat[si].code[f] = o.code[f];
                    } else {
                        o.code[f] = eng.ssat[si].code[f];
                    }
                }
            }
        }
    }
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240060.0).contains(&inp.time_gps_s) {
        eprintln!("vsatdbg t={:.0} nvsat={}", inp.time_gps_s, 0);
    }
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240060.0).contains(&inp.time_gps_s) {
        for o in obs_channels[0].iter().take(6) {
            let si = (o.sat - 1) as usize;
            eprintln!(
                "lockdbg t={:.0} sat{} lock={:?} slip={:?}",
                inp.time_gps_s, o.sat, eng.ssat[si].lock, eng.ssat[si].slip
            );
        }
    }
    // ---- measurement update: upstream niter=1 × MAXREF reference rotation.
    // A failed postfit validation restores the pre-update state and retries with
    // every reference satellite chosen by earlier attempts excluded per
    // (system group, frequency/code slot).
    struct AcceptedMeas {
        out: crate::ddres::DdresOut,
        h: Vec<f64>,
        rt: crate::filter::ResidTestOut,
        v_acc: Vec<f64>,
        h_acc: Vec<f64>,
        r_acc: Vec<f64>,
        pre_x: Vec<f64>,
    }

    // upstream reruns prefit zdres for every MAXREF attempt with cpc/pt0
    // reloaded from the persistent pre-epoch state. The repair is therefore
    // redetected and *added* on each attempt; ddres zeroes only the entries
    // for satellites that actually enter DD residuals. An unused entry can
    // legitimately accumulate over retries in upstream's epoch-local pbslip.
    let pbias_initial: Vec<Vec<Vec<f64>>> = obs_channels
        .iter()
        .map(|obs| obs.iter().map(|o| o.pbias_slip.clone()).collect())
        .collect();
    for obs in obs_channels.iter_mut() {
        for o in obs.iter_mut() {
            o.pbias_slip.fill(0.0);
        }
    }
    let mut ref_exclude: Vec<(usize, usize, i32)> = Vec::new();
    let mut accepted: Option<AcceptedMeas> = None;
    let mut latest_correction: Option<Vec<f64>> = None;

    for _refiter in 0..MAXREF {
        for (obs, initial) in obs_channels.iter_mut().zip(pbias_initial.iter()) {
            add_pbias_detection(obs, initial);
        }
        let out = ddres_epoch_attempt(
            &eng.layout,
            &eng.x,
            &obs_channels,
            &inp.tropmapf_base,
            merge
                .filter(|_| merge_active)
                .map(|m| m.tropmapf_base_ch.as_slice()),
            &inp.ddopt,
            nx,
            &ref_exclude,
            inp.varerr,
            if merge_active {
                merge.map(|m| m.rover_order.as_slice()).unwrap_or(&[])
            } else {
                &[]
            },
            if merge_active {
                merge.map(|m| m.mode).unwrap_or(0)
            } else {
                0
            },
            merge.map(|m| m.same_facility).unwrap_or(false),
        );
        commit_ddres_residual_status(&mut eng.ssat, &out.resp, &out.resc);
        if merge_active {
            merge_use_ch_lifecycle(
                eng,
                inp,
                &out,
                merge.map(|m| m.same_facility).unwrap_or(false),
                true,
            );
        }
        let prefilter_x = eng.x.clone();
        let prefilter_p = eng.p.clone();
        if out.v.is_empty() {
            break;
        }
        // fidelity: upstream ddres consumes pbslip entries while using them in
        // residual formation, but the caller immediately restores xp before
        // filter2. Keep the same one-shot consumption across MAXREF retries
        // without treating the repair as a direct state correction.
        for &(sat, f, _) in &out.pbias_applied {
            for obs in obs_channels.iter_mut() {
                if let Some(o) = obs.iter_mut().find(|o| o.sat == sat) {
                    if f < o.pbias_slip.len() {
                        o.pbias_slip[f] = 0.0;
                    }
                }
            }
        }
        let nv = out.v.len();
        let mut h = vec![0.0f64; nx * nv];
        for (col, row) in out.h.iter().enumerate() {
            for (r, &val) in row.iter().enumerate() {
                h[r + col * nx] = val;
            }
        }
        // fidelity: upstream ddres marks vsat as soon as a DD residual is
        // formed, before residual_test/filter2 reads and possibly clears it.
        for &(sat, f) in &out.vsat {
            let si = (sat - 1) as usize;
            if si < eng.ssat.len() && f < eng.ssat[si].vsat.len() {
                eng.ssat[si].vsat[f] = true;
                eng.ssat[si].vs = true;
            }
        }
        let r = crate::ddres::ddcov(&out.nb, &out.ri, &out.rj, nv);
        let q_full = innovation_covariance(&eng.x, &h, &eng.p, &r, nx, nv);
        let rt = crate::filter::residual_test(
            &out.vflg,
            &out.v,
            &q_full,
            nv,
            inp.maxinno,
            inp.maxinno_ext,
            inp.ddopt.nf,
            &crate::state::CHISQR,
            if inp.dynamics { 9 } else { 3 },
            |sat, freq| {
                eng.ssat
                    .get(sat)
                    .and_then(|sb| sb.vsat.get(freq))
                    .copied()
                    .unwrap_or(false)
            },
        );
        // fidelity: upstream residual_test overwrites prtk_ctx.chisq on every
        // validation pass; the later postfit pass is the decisive value.
        eng.chisq = rt.chisq;
        eng.last_rejected = rt.rejected_phase.clone();
        apply_residual_test_status(eng, &rt);
        let (v_acc, h_acc, r_acc) = crate::filter::select_rows(&out.v, &h, &r, &rt.iv, nx, nv);
        let kacc = rt.iv.len();
        let updated = if kacc == 0 {
            // upstream filter2 returns before the gain when every measurement
            // is rejected, but this is not a matrix error: xp=x and Pp=P.
            Some((eng.x.clone(), eng.p.clone()))
        } else {
            filter2_update(&eng.x, &eng.p, &h_acc, &v_acc, &r_acc, nx, kacc).map(|u| (u.xp, u.pp))
        };
        let Some((xp, pp)) = updated else {
            for &rf in &out.refs {
                if !ref_exclude.contains(&rf) {
                    ref_exclude.push(rf);
                }
            }
            eng.x.clone_from(&prefilter_x);
            eng.p.clone_from(&prefilter_p);
            continue;
        };
        latest_correction = Some((0..nx).map(|i| xp[i] - prefilter_x[i]).collect());
        eng.x = xp;
        eng.p = pp;

        // fidelity: upstream SND validation recomputes nonlinear zero-difference
        // residuals at xp and runs filter2(..., flg=1) only as a validation; it
        // never applies a second Kalman update. Legacy harnesses without a
        // reassembly closure keep the prior linear-validation approximation.
        macro_rules! validate_out2 {
            ($out2:expr) => {{
                let out2 = $out2;
                let nv2 = out2.v.len();
                if nv2 == nv && out2.vflg == out.vflg {
                    // fidelity: postfit zdres/ddres marks formed residuals valid
                    // again in rtk->ssat before filter2 stage-1 re-evaluates them.
                    for &(sat, fr) in &out2.vsat {
                        let si = (sat - 1) as usize;
                        if si < eng.ssat.len() && fr < eng.ssat[si].vsat.len() {
                            eng.ssat[si].vsat[fr] = true;
                            eng.ssat[si].vs = true;
                        }
                    }
                    let r2 = crate::ddres::ddcov(&out2.nb, &out2.ri, &out2.rj, nv2);
                    let q2 = innovation_covariance(&eng.x, &h, &eng.p, &r2, nx, nv2);
                    let rt2 = crate::filter::residual_test(
                        &out2.vflg,
                        &out2.v,
                        &q2,
                        nv2,
                        inp.maxinno,
                        inp.maxinno_ext,
                        inp.ddopt.nf,
                        &crate::state::CHISQR,
                        if inp.dynamics { 9 } else { 3 },
                        |sat, freq| {
                            eng.ssat
                                .get(sat)
                                .and_then(|sb| sb.vsat.get(freq))
                                .copied()
                                .unwrap_or(false)
                        },
                    );
                    eng.chisq = rt2.chisq;
                    apply_residual_test_status(eng, &rt2);
                    Some(rt2.chisq)
                } else {
                    None
                }
            }};
        }
        let mut validated = if merge_active {
            merge.and_then(|m| m.reassemble).is_none()
        } else {
            inp.reassemble.is_none()
        };
        let rr_now = [eng.x[0], eng.x[1], eng.x[2]];
        if merge_active {
            if let Some(re) = merge.and_then(|m| m.reassemble) {
                let obs2_ch = re(&rr_now, &eng.ssat);
                if obs2_ch.iter().any(|obs| !obs.is_empty()) {
                    let out2 = ddres_epoch_attempt(
                        &eng.layout,
                        &eng.x,
                        &obs2_ch,
                        &inp.tropmapf_base,
                        merge.map(|m| m.tropmapf_base_ch.as_slice()),
                        &inp.ddopt,
                        nx,
                        &ref_exclude,
                        inp.varerr,
                        merge.map(|m| m.rover_order.as_slice()).unwrap_or(&[]),
                        merge.map(|m| m.mode).unwrap_or(0),
                        merge.map(|m| m.same_facility).unwrap_or(false),
                    );
                    commit_ddres_residual_status(&mut eng.ssat, &out2.resp, &out2.resc);
                    merge_use_ch_lifecycle(
                        eng,
                        inp,
                        &out2,
                        merge.map(|m| m.same_facility).unwrap_or(false),
                        false,
                    );
                    if let Some(chi) = validate_out2!(out2) {
                        validated = chi < 100.0;
                    }
                }
            }
        } else if let Some(re) = inp.reassemble {
            let obs2 = re(&rr_now, &eng.ssat);
            if !obs2.is_empty() {
                let obs2_ch = vec![obs2];
                let out2 = ddres_epoch_attempt(
                    &eng.layout,
                    &eng.x,
                    &obs2_ch,
                    &inp.tropmapf_base,
                    None,
                    &inp.ddopt,
                    nx,
                    &ref_exclude,
                    inp.varerr,
                    &[],
                    0,
                    false,
                );
                commit_ddres_residual_status(&mut eng.ssat, &out2.resp, &out2.resc);
                if let Some(chi) = validate_out2!(out2) {
                    validated = chi < 100.0;
                }
            }
        }

        if validated {
            accepted = Some(AcceptedMeas {
                out,
                h,
                rt,
                v_acc,
                h_acc,
                r_acc,
                pre_x: prefilter_x.clone(),
            });
            break;
        }
        for &rf in &out.refs {
            if !ref_exclude.contains(&rf) {
                ref_exclude.push(rf);
            }
        }
        eng.x.clone_from(&prefilter_x);
        eng.p.clone_from(&prefilter_p);
    }

    // fidelity: adaptive ionosphere process noise uses the final stage-0
    // correction of the epoch. In the upstream epilogue this update happens
    // even when validation ultimately rejects the state commit.
    if inp.adaptive_iono && eng.layout.ni > 0 {
        if let Some(correction) = latest_correction {
            for o in inp.obs.iter() {
                let j = eng.layout.ii(o.sat as usize);
                if j < nx {
                    let vd = correction[j];
                    let qp = vd * vd;
                    let qq = eng.q[j + j * nx];
                    eng.q[j + j * nx] = inp.forgetion * qq
                        + (1.0 - inp.forgetion) * inp.afgainion * inp.afgainion * qp;
                }
            }
        }
    }

    let Some(acc) = accepted else {
        eng.sol.stat = SOLQ_NONE;
        return;
    };
    let AcceptedMeas {
        out,
        h,
        rt,
        v_acc,
        h_acc,
        r_acc,
        pre_x,
    } = acc;
    let nv = out.v.len();
    let kacc = rt.iv.len();
    let x_pre_update = pre_x.clone();

    if std::env::var("RESID_DEBUG").is_ok() && (inp.time_gps_s - 1566922200.0).abs() < 1.5 {
        for &(sat, f, r) in out.resp.iter().chain(out.resc.iter()) {
            eprintln!("resid231000 sat{} f{} r={:.4}", sat, f, r);
        }
    }
    if std::env::var("RESP_DUMP").is_ok() {
        for &(sat, f, r) in out.resp.iter() {
            eprintln!(
                "respd t={:.0} sat{} f{} r={:.4} P",
                inp.time_gps_s, sat, f, r
            );
        }
        for &(sat, f, r) in out.resc.iter() {
            eprintln!(
                "respd t={:.0} sat{} f{} r={:.4} C",
                inp.time_gps_s, sat, f, r
            );
        }
    }
    if std::env::var("VDUMP").is_ok() && (inp.time_gps_s as i64 % 50) == 0 {
        for row in 0..nv {
            let fl = out.vflg.get(row).copied().unwrap_or(0);
            let sat2 = ((fl >> 8) & 0xFF) as usize;
            let ty = (fl >> 4) & 0xF;
            let fr = fl & 0xF;
            eprintln!("vdump sat{} ty{} f{} v={:.4}", sat2, ty, fr, out.v[row]);
        }
    }

    // fidelity: upstream validation chi comes from POSTFIT residuals. When the
    // nonlinear reassembly lane is unavailable, the linear-model exact identity
    // v_post = v - H·dx is the legacy approximation.
    {
        let dx: Vec<f64> = (0..nx).map(|i| eng.x[i] - pre_x[i]).collect();
        let mut vv = 0.0;
        let mut cnt = 0usize;
        for (row, vr) in v_acc.iter().enumerate().take(kacc) {
            let fl = if rt.iv[row] < out.vflg.len() {
                out.vflg[rt.iv[row]]
            } else {
                0
            };
            let ty = (fl >> 4) & 0xF;
            if ty != 0 {
                continue;
            }
            let mut corr = 0.0;
            for (c, &dc) in dx.iter().enumerate().take(nx) {
                let hv = h_acc.get(c + row * nx).copied().unwrap_or(0.0);
                if hv != 0.0 {
                    corr += hv * dc;
                }
            }
            let vp = vr - corr;
            let q = r_acc
                .get(row + row * kacc)
                .copied()
                .unwrap_or(1.0)
                .max(1e-6);
            vv += vp * vp / q;
            cnt += 1;
        }
        let np = 3usize;
        eng.postfit_chi = if cnt > np {
            vv / crate::state::CHISQR[(cnt - np - 1).min(crate::state::CHISQR.len() - 1)]
        } else {
            0.0
        };
    }
    // experiment: upstream runs a second filter pass per epoch (SND stage) —
    // cheap approximation without zdres recompute: reapply the same
    // measurement set once more. convergence weight doubles
    if std::env::var("TWO_PASS").is_ok() {
        // fidelity approximation: upstream SND recomputes zdres residuals at
        // the updated state — the linear-model equivalent is v2 = v - H·dx
        // with dx the first-pass correction. validated residuals then refine
        let dx: Vec<f64> = (0..nx)
            .map(|i| eng.x.get(i).copied().unwrap_or(0.0) - pre_x.get(i).copied().unwrap_or(0.0))
            .collect();
        let mut v2 = v_acc.clone();
        for (row, v2r) in v2.iter_mut().enumerate().take(kacc) {
            let mut corr = 0.0;
            for (c, &dc) in dx.iter().enumerate().take(nx) {
                let hv = h_acc.get(c + row * nx).copied().unwrap_or(0.0);
                if hv != 0.0 {
                    corr += hv * dc;
                }
            }
            *v2r -= corr;
        }
        if let Some(upd2) = filter2_update(&eng.x, &eng.p, &h_acc, &v2, &r_acc, nx, kacc) {
            eng.x = upd2.xp;
            eng.p = upd2.pp;
        }
    }
    // fidelity: upstream symmetrizes the covariance after every update —
    // roundoff asymmetry otherwise accumulates into the AR covariance chain
    for i in 0..nx {
        for j in 0..i {
            let v = (eng.p[i + j * nx] + eng.p[j + i * nx]) * 0.5;
            eng.p[i + j * nx] = v;
            eng.p[j + i * nx] = v;
        }
    }
    // satellite bookkeeping — fidelity: upstream ddres sets vsat per satellite
    // with formed residuals; the port counts distinct measurement satellites
    // directly and mirrors lock/outc into ssat for the AR gates
    // fidelity: upstream counts satellites whose L1 phase DD residual formed
    // (`ssat.vsat[0]`), not mere corrected-observation presence. In merge mode
    // especially, assembled channel rows can exist without entering any DD pair.
    let mut distinct: Vec<i32> = inp.obs.iter().map(|o| o.sat).collect();
    distinct.sort();
    distinct.dedup();
    // fidelity: upstream sol.ns scans the current rover observation list,
    // not every persistent satellite slot. A satellite absent this epoch does
    // not contribute even if its stale vsat flag has not yet timed out.
    eng.sol.ns = distinct
        .iter()
        .filter(|&&sat| {
            eng.ssat
                .get((sat - 1) as usize)
                .and_then(|ss| ss.vsat.first())
                .copied()
                .unwrap_or(false)
        })
        .count();
    eng.sol_ns_written = true;
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240060.0).contains(&inp.time_gps_s) {
        eprintln!(
            "vsatdbg t={:.0} nvsat={} sample={:?}",
            inp.time_gps_s,
            out.vsat.len(),
            out.vsat.iter().take(6).collect::<Vec<_>>()
        );
    }
    // fidelity: upstream ppp_rtk line ~3149 — lock/outc/vsat update ONLY for
    // satellites with formed DD residuals (correction-valid), never for mere
    // observation presence; outc resets here, not in the presence scan
    for &(sat, f) in &out.vsat {
        let si = (sat - 1) as usize;
        if si < eng.ssat.len() && f < eng.ssat[si].vsat.len() {
            if !eng.ssat[si].vsat[f] {
                continue;
            }
            eng.ssat[si].lock[f] += 1;
            eng.ssat[si].outc[f] = 0;
            if std::env::var("LOCKDBG").is_ok()
                && (1749240050.0..1749240053.0).contains(&inp.time_gps_s)
                && sat == 8
                && f == 0
            {
                eprintln!(
                    "incdbg t={:.0} sat8f0 lock={}",
                    inp.time_gps_s, eng.ssat[si].lock[f]
                );
            }
        }
    }
    for &sat in &distinct {
        let si = (sat - 1) as usize;
        if si < eng.ssat.len() {
            let _ = si;
            if std::env::var("LOCK_DEBUG").is_ok()
                && (1566921620.0..=1566921640.0).contains(&inp.time_gps_s)
            {
                eprintln!(
                    "lock t={:.0} sat{} l0={}",
                    inp.time_gps_s, sat, eng.ssat[si].lock[0]
                );
            }
        }
    }
    if eng.sol.ns < 4 {
        eng.sol.stat = SOLQ_NONE;
    } else {
        eng.sol.stat = SOLQ_FLOAT;
    }
    // ---- ambiguity resolution
    eng.sol.ratio = 0.0;
    let posvar = (eng.p[0] + eng.p[1 + nx] + eng.p[2 + 2 * nx]) / 3.0;
    if eng.sol.stat != SOLQ_NONE && (inp.posvar_ar_gate <= 0.0 || posvar <= inp.posvar_ar_gate) {
        for o in &inp.obs {
            let ssat = &mut eng.ssat[(o.sat - 1) as usize];
            ssat.sys = o.sys;
            /* structural fallback for direct engine harnesses that bypass
            rtksvr's shared-ssat SPP propagation. In the realtime/upstream path
            pntpos geometry is authoritative and must not be overwritten by
            SSR-corrected measurement azel. */
            if ssat.az == 0.0 && ssat.el == 0.0 {
                ssat.az = o.azel[0];
                ssat.el = o.azel[1];
            }
        }
        if std::env::var("IBX_DEBUG").is_ok() && (1566921639.0 - inp.time_gps_s).abs() < 0.5 {
            for sat in [26usize, 86, 89, 80] {
                let i0 = eng.layout.ib(sat, 0);
                let i1 = eng.layout.ib(sat, 1);
                eprintln!(
                    "ibx sat{} f0={:.2} f1={:.2} lock={:?} slip={:?} vsat={:?}",
                    sat,
                    eng.x.get(i0).copied().unwrap_or(-999.0),
                    eng.x.get(i1).copied().unwrap_or(-999.0),
                    eng.ssat[sat - 1].lock,
                    eng.ssat[sat - 1].slip,
                    eng.ssat[sat - 1].vsat,
                );
            }
        }
        let pairs = ddmat(
            &eng.x,
            &eng.layout,
            &mut eng.ssat,
            nf,
            inp.elmaskar,
            inp.glomodear,
            inp.qzsmodear,
        );
        // experiment infrastructure: per-satellite correction maturity — continuous
        // presence in the DD pair set. upstream's rotation-delayed SSR delivery makes
        // every satellite's corrections naturally mature before its first fixation
        // event; our lookahead feed delivers them early (ledger 12-26). CORRMAT_T
        // emulates the maturity delay per satellite: pairs involving satellites
        // younger than CORRMAT_T seconds are excluded from AR resolution (kept in
        // the filter — partial-AR style), so fixation lotteries only run on mature
        // lanes. default 0 = disabled.
        {
            // fidelity note: clock keys on correction validity (vsat), not pair
            // formation — upstream's maturity emerges from correction availability
            // (vsat jumps at rotation completion, fixation follows ~minlock later);
            // pair presence would over-delay the gate by the lock-acquisition time
            let mut present = [false; 300];
            for (si, ss) in eng.ssat.iter().enumerate().take(300) {
                present[si] = ss.vsat.iter().any(|&v| v);
            }
            for (si, cs) in eng.corr_since.iter_mut().enumerate() {
                if present[si] {
                    if *cs == 0.0 {
                        *cs = inp.time_gps_s;
                    }
                } else {
                    *cs = 0.0;
                }
            }
        }
        // 12-26 verdict: CORRMAT_T=60 is the default — the gate emulates upstream's
        // emergent correction maturity (SSR bias rotation completes in ~60s; upstream
        // vsat jumps at rotation completion and fixation follows ~minlock later).
        // evidence: 239Q dist 0.341→0.019 median with first-fix +62 vs upstream +65;
        // 157U dist 0.043→0.012, coverage still beating upstream both datasets.
        // T=30/45 experiments cure the startup but lose late-rise satellite lotteries
        // (terminal U -0.177) — 60s matches the physical rotation period.
        // CORRMAT_T=0 disables (experiment path).
        let corrmat_t: f64 = inp.corrmat_t;
        let mut pairs = pairs;
        if corrmat_t > 0.0 {
            let mut fi = Vec::new();
            let mut fj = Vec::new();
            for k in 0..pairs.nb {
                let si = pairs.ind_i[k] % 300;
                let sj = pairs.ind_j[k] % 300;
                let age_i = inp.time_gps_s - eng.corr_since[si];
                let age_j = inp.time_gps_s - eng.corr_since[sj];
                if eng.corr_since[si] > 0.0
                    && eng.corr_since[sj] > 0.0
                    && age_i >= corrmat_t
                    && age_j >= corrmat_t
                {
                    fi.push(pairs.ind_i[k]);
                    fj.push(pairs.ind_j[k]);
                }
            }
            pairs = crate::resamb::DdPairs {
                nb: fi.len(),
                ind_i: fi,
                ind_j: fj,
            };
        }
        let ar_t0: f64 = std::env::var("AR_T0")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1566923600.0);
        if std::env::var("AR_DEBUG").is_ok()
            && inp.time_gps_s - inp.time_gps_s.floor() < 1.0
            && (ar_t0..=ar_t0 + 60.0).contains(&inp.time_gps_s)
        {
            eprintln!(
                "ar ep t={:.0} nb={} minamb={}",
                inp.time_gps_s, pairs.nb, inp.minamb
            );
        }
        // experiment gate: MIN_AR_T=<gps-time> suppresses AR before that epoch —
        // tests whether premature fixation on immature corrections causes wrong-lane
        // integer selection (12-26: upstream first-valid SSR biases at +21/+60s while
        // our feed alignment delivers them earlier — fixation before maturity is the
        // wrong-lane candidate mechanism)
        // fidelity emulation: upstream cannot fix before the SSR bias rotation
        // completes (~+60s after stream start — trace evidence: first-valid phase
        // biases at +21s GAL/+60s GPS+QZS, vsat jumps 2→11 at +60, first fix +65s).
        // Our feed alignment delivers the same biases ~40s early (stream lookahead,
        // ledger 12-26), which lets AR fix at +19s on an unconverged float filter —
        // wrong-lane integer selection locked by hold (experiment verdict: delaying
        // AR past maturity cures 239Q 0.341m→0.071m). Until stream timing is bit-
        // faithful, emulate the maturity delay: suppress AR for the first 60s after
        // filter start. MIN_AR_T overrides with an absolute gps-time gate.
        // 12-26 verdict: a blanket time gate is NOT acceptable as default — it
        // trades one fixation lottery for another (157U regression: fixed 3437→
        // 3254, dist 0.043→0.207m). The maturity mechanism is proven (239Q
        // 0.341→0.071m with late fixation) but the correct implementation is
        // feed-timing fidelity, not time gates. MIN_AR_T stays as experiment-only.
        let min_ar_t: f64 = std::env::var("MIN_AR_T")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        if pairs.nb >= inp.minamb.max(2) && inp.time_gps_s >= min_ar_t {
            let (y, mut qb, _qab) = resamb_assemble(&eng.x, &eng.p, &eng.layout, &pairs, nx);
            // lambda integer search — reuse the mrtk-rtk implementation through
            // a plain transpose: upstream lambda(n,2,a,q,F,s) expects the float
            // vector and covariance; the port lives in mrtk-rtk::lambda
            let mut f_out = vec![0.0f64; pairs.nb * 2];
            let mut s_out = vec![0.0f64; 2];
            if std::env::var("AR_DEBUG").is_ok()
                && inp.time_gps_s - inp.time_gps_s.floor() < 1.0
                && (ar_t0..=ar_t0 + 60.0).contains(&inp.time_gps_s)
            {
                let fracs: Vec<String> = y
                    .iter()
                    .take(10)
                    .map(|v| format!("{:.3}", v - v.round()))
                    .collect();
                eprintln!("ar y-fracs: [{}]", fracs.join(","));
                // per-frequency fractional means — the half-cycle split test
                let na = eng.layout.nr();
                let mut sums = [0.0f64; 2];
                let mut cnts = [0usize; 2];
                for (k, v) in y.iter().enumerate() {
                    let ii = pairs.ind_i.get(k).copied().unwrap_or(0);
                    let fq = if ii >= na { (ii - na) / 300 } else { 9 };
                    if fq < 2 {
                        sums[fq] += (v - v.round()).abs();
                        cnts[fq] += 1;
                    }
                }
                eprintln!(
                    "ar fracmeans f0={:.3}(n{}) f1={:.3}(n{})",
                    sums[0] / cnts[0].max(1) as f64,
                    cnts[0],
                    sums[1] / cnts[1].max(1) as f64,
                    cnts[1]
                );
                let qd: Vec<String> = (0..pairs.nb.min(6))
                    .map(|k| format!("{:.4}", qb[k + k * pairs.nb]))
                    .collect();
                eprintln!("ar qdiag: {}", qd.join(" "));
                let r0: Vec<String> = (0..pairs.nb.min(6))
                    .map(|k| format!("{:.4}", qb[k]))
                    .collect();
                eprintln!("ar qrow0: {}", r0.join(" "));
                // pairs composition: (sat_ref,sat_other,freq) decoded from state indexes
                let na = eng.layout.nr();
                let comp: Vec<String> = (0..pairs.nb.min(12))
                    .map(|k| {
                        let ii = pairs.ind_i[k];
                        let jj = pairs.ind_j[k];
                        let dec = |x: usize| {
                            if x < na {
                                return format!("?{}", x);
                            }
                            let b = x - na;
                            let f = b / 300;
                            let sat = b % 300 + 1;
                            format!("{}f{}", sat, f)
                        };
                        format!("{}-{}", dec(jj), dec(ii))
                    })
                    .collect();
                eprintln!("ar pairs: {}", comp.join(" "));
                // frequency histogram — ind are bias-block-relative offsets
                let mut fcnt = [0usize; 3];
                for &ii in pairs.ind_i.iter().take(pairs.nb) {
                    let f = (ii / 300).min(2);
                    fcnt[f] += 1;
                }
                let sats: Vec<String> = (0..pairs.nb)
                    .map(|k| {
                        format!(
                            "{}s{}f{}",
                            k,
                            pairs.ind_j[k] % 300 + 1,
                            pairs.ind_j[k] / 300
                        )
                    })
                    .collect();
                eprintln!(
                    "ar fcnt f0={} f1={} f2={} detail: {}",
                    fcnt[0],
                    fcnt[1],
                    fcnt[2],
                    sats.join(" ")
                );
            }
            if std::env::var("ROUNDY_DEBUG").is_ok() && pairs.nb >= 10 {
                // integer-consistency cost: (y-round(y))' Qb^-1 (y-round(y)) —
                // small = measurements consistent with integers (convergence
                // problem); large = measurement inconsistency proven
                let mut qbinv = qb.clone();
                let inv_ok = crate::filter::matinv_cm(&mut qbinv, pairs.nb);
                if inv_ok {
                    let mut cost = 0.0;
                    let mut norm = 0.0;
                    for a in 0..pairs.nb {
                        let fa = y[a] - y[a].round();
                        for b in 0..pairs.nb {
                            let fb = y[b] - y[b].round();
                            cost += fa * qbinv[a + b * pairs.nb] * fb;
                        }
                        norm += fa.abs();
                    }
                    eprintln!(
                        "roundy t={:.0} cost={:.1} meanabsfrac={:.3}",
                        inp.time_gps_s,
                        cost.sqrt(),
                        norm / pairs.nb as f64
                    );
                    if std::env::var("ROUNDY_SYS").is_ok() {
                        // per-system frac means — settles measurement-bug vs
                        // geometry-artifact for the Galileo poison question
                        let mut gpsf = Vec::new();
                        let mut galf = Vec::new();
                        let mut qzsf = Vec::new();
                        for a in 0..pairs.nb {
                            let sat = pairs.ind_j[a] % 300 + 1;
                            let fa = (y[a] - y[a].round()).abs();
                            if sat <= 32 {
                                gpsf.push(fa);
                            } else if sat <= 95 {
                                galf.push(fa);
                            } else {
                                qzsf.push(fa);
                            }
                        }
                        let mean = |v: &Vec<f64>| {
                            if v.is_empty() {
                                0.0
                            } else {
                                v.iter().sum::<f64>() / v.len() as f64
                            }
                        };
                        eprintln!(
                            "roundy-sys gps={:.3}(n{}) gal={:.3}(n{}) qzs={:.3}(n{})",
                            mean(&gpsf),
                            gpsf.len(),
                            mean(&galf),
                            galf.len(),
                            mean(&qzsf),
                            qzsf.len()
                        );
                        if std::env::var("ROUNDY_SAT").is_ok() {
                            // per-satellite per-frequency fractional detail — pinpoints
                            // whether the Galileo poison is constellation-wide or
                            // satellite/frequency-specific
                            let mut det: Vec<String> = Vec::new();
                            for a in 0..pairs.nb {
                                let jj = pairs.ind_j[a];
                                let sat = jj % 300 + 1;
                                let fq = jj / 300;
                                let fr = y[a] - y[a].round();
                                det.push(format!("s{}f{}={:+.2}", sat, fq, fr));
                            }
                            eprintln!("roundy-sat t={:.0} {}", inp.time_gps_s, det.join(" "));
                        }
                    }
                }
            }
            if std::env::var("QBDUMP").is_ok() && pairs.nb >= 10 {
                eprint!("qbdump nb={} t={:.0} y:", pairs.nb, inp.time_gps_s);
                for v in y.iter().take(pairs.nb) {
                    eprint!(" {:.6}", v);
                }
                eprintln!();
                eprint!("qbpairs:");
                for k in 0..pairs.nb {
                    eprint!(
                        " {}-{}f{}",
                        pairs.ind_i[k] % 300 + 1,
                        pairs.ind_j[k] % 300 + 1,
                        pairs.ind_i[k] / 300
                    );
                }
                eprintln!();
                eprint!("qbmat:");
                for v in qb.iter().take(pairs.nb * pairs.nb) {
                    eprint!(" {:.6}", v);
                }
                eprintln!();
            }
            if std::env::var("STAGE").is_ok() {
                eprintln!("stage pre-lambda nb={}", pairs.nb);
            }
            let info = lambda_search(pairs.nb, &y, &mut qb, &mut f_out, &mut s_out);
            if std::env::var("STAGE").is_ok() {
                eprintln!("stage post-lambda info={}", info);
            }
            if info == 0 {
                let b: Vec<f64> = f_out[..pairs.nb].to_vec();
                // fidelity: upstream thres=qf[alphaar][nb-1] — F-test table
                // (alphaar=4 for the claslib 10% config), not a fixed 3.0
                let thres = if inp.alphaar < 6 && pairs.nb >= 2 && pairs.nb - 1 < 60 {
                    crate::resamb::QF[inp.alphaar][pairs.nb - 1]
                } else {
                    inp.thresar
                };
                let res =
                    resamb_validate(&eng.x, &eng.p, &eng.layout, &pairs, nx, &b, &s_out, thres);
                if std::env::var("AR_DEBUG").is_ok()
                    && inp.time_gps_s - inp.time_gps_s.floor() < 1.0
                    && (1566923600.0..=1566923660.0).contains(&inp.time_gps_s)
                {
                    eprintln!(
                        "ar validate ratio={:.2} fixed={} chisq={:.2}",
                        res.ratio, res.fixed, eng.chisq
                    );
                }
                if let Ok(w) = std::env::var("AR_T0") {
                    // first-fix window probe: AR_T0=<unix epoch start> prints
                    // ratio/thres/nb per validation for 150s from the anchor
                    if let Ok(t0) = w.parse::<f64>() {
                        if (t0..t0 + 150.0).contains(&inp.time_gps_s) {
                            eprintln!(
                                "arval t={:.0} ratio={:.2} thres={:.2} nb={} fixed={}",
                                inp.time_gps_s, res.ratio, thres, pairs.nb, res.fixed
                            );
                        }
                    }
                }
                eng.sol.ratio = res.ratio;
                // fidelity: upstream trace level-3 validation-failure line —
                // the claslib_ppp_rtk_alpha test greps "nb=14 thres=5.93" from
                // the trace (alpha="0.1%" row 0 at nb=14). TRACEAR=1 emits to
                // stderr; s printed as s[1]/s[0] per the upstream format
                if !res.fixed && std::env::var("TRACEAR").is_ok() {
                    eprintln!(
                        "ambiguity validation failed (nb={} thres={:.2} ratio={:.2} s={:.2}/{:.2})",
                        pairs.nb, thres, res.ratio, s_out[1], s_out[0]
                    );
                }
                // fidelity: upstream separates ratio-validation success from
                // final fixed-solution acceptance. The PAR search is decided by
                // ratio alone; the TRD nonlinear post-fix chi validation runs
                // once, after the winning full/reduced candidate is known.
                let mut ar_success = res.fixed;
                let mut res_final = res;
                // fidelity: upstream partial AR (posopt[6]) — elevation-ascending
                // satellite exclusion trials when the full set fails validation;
                // each trial temporarily drops the satellite from AR pairing
                if !ar_success && inp.partial_ar {
                    let mut order: Vec<usize> = (0..eng.ssat.len())
                        .filter(|&si| eng.ssat[si].vsat.iter().any(|&v| v))
                        .collect();
                    order.sort_by(|&a, &b| {
                        eng.ssat[a]
                            .el
                            .partial_cmp(&eng.ssat[b].el)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                    // fidelity: upstream caps the permanent-exclusion rounds at
                    // armaxdelsat (4 in the claslib config) — unlimited trials
                    // over-fix on noise
                    // fidelity: upstream partial AR — armaxdelsat (4) rounds of
                    // compounding permanent exclusion: each round trials every
                    // candidate temporarily; when no trial validates the
                    // best-ratio candidate is permanently excluded and the round
                    // repeats (mrtk_ppp_rtk.c:3192-3256). excluded satellites
                    // self-skip through the missing-lock count so the elevation
                    // order computed once stays valid across rounds
                    // ledger-documented compromise: the compounding
                    // permanent-exclusion rounds triple fix coverage (157U
                    // 2160→3218) but cascade into the hold pinning chain and
                    // double fixed-epoch deviation — gated behind PARPERM until
                    // the hold-chi semantics align with upstream
                    // fidelity: upstream partial_ar runs the full armaxdelsat=4
                    // compounding rounds unconditionally (conf partial_ar=true) —
                    // the cascade that motivated the single-round default was an
                    // artifact of the Galileo-poisoned ignition window, not the
                    // mechanism itself (GALDELAY experiment: +136/3433/0.092)
                    // fidelity: upstream ppp_rtk PAR is the subset search
                    // (mrtk_ppp_rtk.c:3195-3235): armaxdelsat=4 compounding
                    // rounds, each trialling every elevation-sorted candidate;
                    // the manage_amb_LAMBDA rotation belongs to the legacy RTK
                    // lane, not this one (12-24 reversal)
                    let par_rounds = 4;
                    for _round in 0..par_rounds {
                        if std::env::var("STAGE").is_ok() {
                            eprintln!("stage par-round");
                        }
                        if ar_success {
                            break;
                        }
                        let mut exsat: i32 = 0;
                        let mut best_ratio = 0.0f64;
                        'trials: for &si in &order {
                            if eng.ssat[si].el <= inp.elmaskar {
                                continue;
                            }
                            // skip satellites with >1 frequency missing lock
                            let mut missing = 0;
                            for f in 0..nf {
                                if !eng.ssat[si].vsat[f] || eng.ssat[si].lock[f] <= 0 {
                                    missing += 1;
                                }
                            }
                            if missing > 1 {
                                continue;
                            }
                            let saved: Vec<bool> = eng.ssat[si].vsat.clone();
                            for f in 0..eng.ssat[si].vsat.len() {
                                eng.ssat[si].vsat[f] = false;
                            }
                            let pairs2 = ddmat(
                                &eng.x,
                                &eng.layout,
                                &mut eng.ssat,
                                nf,
                                inp.elmaskar,
                                inp.glomodear,
                                inp.qzsmodear,
                            );
                            // fidelity: upstream arminamb=6 for partial AR
                            // (pos2-arminamb) — smaller reduced sets validate
                            // on noise and produce false fixes
                            if pairs2.nb >= 6 {
                                let (y2, mut qb2, _qab2) =
                                    resamb_assemble(&eng.x, &eng.p, &eng.layout, &pairs2, nx);
                                let mut f2 = vec![0.0f64; pairs2.nb * 2];
                                let mut s2 = vec![0.0f64; 2];
                                if lambda_search(pairs2.nb, &y2, &mut qb2, &mut f2, &mut s2) == 0 {
                                    let b2: Vec<f64> = f2[..pairs2.nb].to_vec();
                                    let thres2 = if inp.alphaar < 6
                                        && pairs2.nb >= 2
                                        && pairs2.nb - 1 < 60
                                    {
                                        crate::resamb::QF[inp.alphaar][pairs2.nb - 1]
                                    } else {
                                        inp.thresar
                                    };
                                    let res2 = resamb_validate(
                                        &eng.x,
                                        &eng.p,
                                        &eng.layout,
                                        &pairs2,
                                        nx,
                                        &b2,
                                        &s2,
                                        thres2,
                                    );
                                    // fidelity-fix: the chi gate was dead (eng.chisq
                                    // always 0.0 in this era) — wrong integers at
                                    // lenient alpha=10% ratios flowed through.
                                    // upstream validates the fixed solution; gate
                                    // on the postfit chi (TRD-pass approximation)
                                    // fidelity: best-ratio trial candidate tracked for permanent exclusion
                                    if res2.ratio > best_ratio {
                                        best_ratio = res2.ratio;
                                        exsat = si as i32 + 1;
                                    }
                                    eng.excsat = si as i32 + 1;
                                    // fidelity: the ratio test decides whether the PAR
                                    // search stops; the chi gate below only decides whether
                                    // that ratio-passing candidate is accepted as SOLQ_FIX.
                                    if res2.fixed {
                                        if std::env::var("AR_DEBUG").is_ok() {
                                            eprintln!(
                                                "par ok: excluded sat{} ratio={:.2}",
                                                si + 1,
                                                res2.ratio
                                            );
                                        }
                                        eng.sol.ratio = res2.ratio;
                                        res_final = res2;
                                        ar_success = true;
                                        break 'trials;
                                    }
                                }
                            }
                            for (f, &v) in saved.iter().enumerate() {
                                eng.ssat[si].vsat[f] = v;
                            }
                        }
                        if ar_success {
                            break;
                        }
                        if exsat > 0 {
                            for f in 0..eng.ssat[(exsat - 1) as usize].vsat.len() {
                                eng.ssat[(exsat - 1) as usize].vsat[f] = false;
                            }
                        } else {
                            break;
                        }
                    }
                }
                let mut postfix_chi = f64::INFINITY;
                if ar_success {
                    // fidelity: restamb increments the lock/AR count of every
                    // reference and pair member as soon as the ratio test passes,
                    // even if nonlinear fixed validation later rejects the FIX.
                    // On a ratio-pass epoch fixed satellites can therefore gain
                    // two lock counts upstream: one in the measurement epilogue
                    // and one here.
                    for ss in eng.ssat.iter_mut() {
                        for fr in 0..nf.min(ss.lock.len()).min(ss.fix.len()) {
                            if ss.fix[fr] == 2 {
                                ss.lock[fr] += 1;
                            }
                        }
                    }
                    let exact = if merge_active {
                        merge.and_then(|m| m.reassemble).and_then(|re| {
                            exact_postfix_chi_multi(
                                &eng.layout,
                                &res_final.xa,
                                re,
                                &inp.ddopt,
                                &merge
                                    .map(|m| m.tropmapf_base_ch.clone())
                                    .unwrap_or_default(),
                                merge.map(|m| m.rover_order.as_slice()).unwrap_or(&[]),
                                merge.map(|m| m.mode).unwrap_or(0),
                                merge.map(|m| m.same_facility).unwrap_or(false),
                                inp.varerr,
                                &h,
                                &eng.x,
                                &eng.p,
                                &out.vflg,
                                &eng.ssat,
                                inp.maxinno,
                                inp.maxinno_ext,
                                inp.dynamics,
                            )
                        })
                    } else {
                        inp.reassemble.and_then(|re| {
                            exact_postfix_chi(
                                &eng.layout,
                                &res_final.xa,
                                re,
                                &inp.ddopt,
                                &inp.tropmapf_base,
                                inp.varerr,
                                &h,
                                &eng.x,
                                &eng.p,
                                &out.vflg,
                                &eng.ssat,
                                inp.maxinno,
                                inp.maxinno_ext,
                                inp.dynamics,
                            )
                        })
                    };
                    let mut exact_postfix = false;
                    if let Some(pfc) = exact {
                        commit_ddres_residual_status(&mut eng.ssat, &pfc.resp, &pfc.resc);
                        /* upstream ddres mutates use_ch even when the Rust
                         * dynamic-shape compatibility check later rejects this
                         * fixed-state validation pass. */
                        if merge_active {
                            update_merge_channel_bookkeeping(eng, &pfc.use_ch, &pfc.refs);
                        }
                        if pfc.dimension_match {
                            postfix_chi = pfc.chi;
                            exact_postfix = true;
                            // fidelity: the fixed-state zdres/ddres recompute marks
                            // every formed residual valid again before residual_test
                            // applies its own rejections.
                            for (sat, fr) in pfc.formed_vsat {
                                let si = (sat - 1) as usize;
                                if si < eng.ssat.len() && fr < eng.ssat[si].vsat.len() {
                                    eng.ssat[si].vsat[fr] = true;
                                    eng.ssat[si].vs = true;
                                }
                            }
                            apply_rejection_status(eng, &pfc.rejected_phase, &pfc.dispersive_rej);
                        }
                    }
                    if !exact_postfix {
                        // fallback for harnesses that explicitly disable nonlinear
                        // reassembly or whose fixed-state pass changes shape;
                        // realtime production passes a reassembler.
                        postfix_chi = postfix_chi_sq(
                            &v_acc,
                            &h_acc,
                            &r_acc,
                            &eng.p,
                            &eng.ssat,
                            &out.vflg,
                            &rt.iv,
                            &res_final.xa,
                            &eng.x,
                            &x_pre_update,
                            nx,
                            kacc,
                            if inp.dynamics { 9 } else { 3 },
                        );
                    }
                    if std::env::var("CHI_DEBUG").is_ok() {
                        eprintln!(
                            "postfix t={:.0} chi={:.2} ratio={:.2}",
                            inp.time_gps_s, postfix_chi, res_final.ratio
                        );
                    }
                }
                let fixed_final = ar_success && postfix_chi < inp.thres_fix.max(1.0);
                if fixed_final {
                    for (i, &v) in res_final.xa.iter().enumerate() {
                        eng.xa[i] = v;
                    }
                    eng.pa.fill(0.0);
                    for (i, &v) in res_final.pa.iter().enumerate() {
                        eng.pa[i] = v;
                    }
                    eng.na_ar = (res_final.pa.len() as f64).sqrt() as usize;
                    eng.sol.stat = SOLQ_FIX;
                    eng.float_count = 0;
                    // fidelity: successful validation marks the pair members
                    // fix[f]=2 — the hold set for subsequent pinning
                    {
                        let pairs_used = &res_final.pairs_used;
                        for &(si, fr) in pairs_used {
                            if si < eng.ssat.len() && fr < eng.ssat[si].fix.len() {
                                eng.ssat[si].fix[fr] = 2;
                            }
                        }
                    }
                    if std::env::var("HOLD_DEBUG").is_ok() {
                        eprintln!(
                            "holdgate: eng.chisq={:.4} postfix={:.1}",
                            eng.chisq, postfix_chi
                        );
                    }
                    // fidelity: holdamb — pin fixed ambiguities as pseudo-
                    // measurements when the post-fix chi-square passes the
                    // stricter hold threshold (0.5)
                    if std::env::var("NO_HOLD").is_err() && postfix_chi < 0.5 {
                        let xa_copy = eng.xa.clone();
                        let layout_ref = &eng.layout;
                        let nx_copy = eng.x.len();
                        let mut x_vec = eng.x.clone();
                        let mut p_vec = eng.p.clone();
                        let nheld = crate::resamb::holdamb(
                            &mut x_vec,
                            &mut p_vec,
                            &xa_copy,
                            &mut eng.ssat,
                            layout_ref,
                            nf,
                            inp.elmaskhold,
                            inp.varholdamb,
                            inp.glomodear,
                            inp.qzsmodear,
                        );
                        let _ = nx_copy;
                        if std::env::var("HOLD_DEBUG").is_ok() {
                            eprintln!("hold nheld={} chisq={:.3}", nheld, eng.chisq);
                        }
                        if nheld > 0 {
                            eng.x = x_vec;
                            eng.p = p_vec;
                        }
                    }
                }
            }
        }
    }
    if std::env::var("BTRK_DEBUG").is_ok() {
        let nep = (inp.time_gps_s - 1566921620.0) as i64;
        if nep % 100 == 50 {
            for psat in [25usize, 26, 31, 32] {
                let ib0 = eng.layout.ib(psat, 0);
                let ib1 = eng.layout.ib(psat, 1);
                let l0 = eng.ssat[psat - 1].lock.first().copied().unwrap_or(0);
                let l1 = eng.ssat[psat - 1].lock.get(1).copied().unwrap_or(0);
                eprintln!(
                    "btrk ep{} sat{} xb0={:.2} xb1={:.2} lock={}/{} slip={:?}",
                    nep,
                    psat,
                    eng.x.get(ib0).copied().unwrap_or(0.0),
                    eng.x.get(ib1).copied().unwrap_or(0.0),
                    l0,
                    l1,
                    eng.ssat[psat - 1].slip
                );
            }
        }
    }
    if std::env::var("IONDUMP").is_ok() && (inp.time_gps_s - 1566922200.0).abs() < 0.5 {
        for psat in [14usize, 25, 26, 29, 31, 32] {
            let ii = eng.layout.ii(psat);
            eprintln!(
                "iondump sat{} iono={:.4}",
                psat,
                eng.x.get(ii).copied().unwrap_or(0.0)
            );
        }
    }
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240053.0).contains(&inp.time_gps_s) {
        eprintln!(
            "endep t={:.0} sat8 lock={:?}",
            inp.time_gps_s, eng.ssat[7].lock
        );
    }
    // fidelity: upstream writes the output solution before the failure reset.
    // Even a SOLQ_NONE epoch exposes the pre-reset filter position/covariance;
    // early returns before correction retrieval never reach this epilogue.
    let fixed = eng.sol.stat == SOLQ_FIX && eng.na_ar >= 3;
    let (pos, cov, nstate) = if fixed {
        ([eng.xa[0], eng.xa[1], eng.xa[2]], &eng.pa, eng.na_ar)
    } else {
        ([eng.x[0], eng.x[1], eng.x[2]], &eng.p, nx)
    };
    eng.sol.rr[..3].copy_from_slice(&pos);
    if nstate >= 3 && cov.len() >= nstate * nstate {
        eng.sol.qr = [
            cov[0],
            cov[1 + nstate],
            cov[2 + 2 * nstate],
            cov[1],
            cov[1 + 2 * nstate],
            cov[2],
        ];
    }
    eng.sol_position_written = true;

    // fidelity: upstream updates the consecutive-FLOAT watchdog from the
    // internal positioning result, and zeroes x on measurement failure. As
    // with the threshold reset, covariance is intentionally left in place.
    if eng.sol.stat == SOLQ_FIX {
        eng.float_count = 0;
    } else if eng.sol.stat == SOLQ_FLOAT {
        eng.float_count += 1;
    }
    if eng.sol.stat == SOLQ_NONE {
        if inp.dynamics {
            eng.x.fill(0.0);
        } else {
            for v in eng.x.iter_mut().skip(3) {
                *v = 0.0;
            }
        }
        eng.tupd_gps_s = 0.0;
    }
    if eng.sol.stat != SOLQ_NONE {
        eng.tupd_gps_s = inp.time_gps_s;
    }
    eng.prev_time = inp.time_gps_s;
}

/// one epoch of the PPP-RTK filter, including the upstream udstate_ppp time
/// update. Existing post-processing callers use this all-in-one lane.
pub fn ppp_rtk_epoch(eng: &mut PppRtkEngine, inp: &EpochInput) {
    ppp_rtk_epoch_impl(eng, inp, true, None)
}

/// measurement/AR half of one epoch after `ppp_rtk_time_update` has already
/// run. Realtime PPP-RTK needs this split because upstream performs the time
/// update before correction retrieval and measurement assembly.
pub fn ppp_rtk_epoch_after_time_update(eng: &mut PppRtkEngine, inp: &EpochInput) {
    ppp_rtk_epoch_impl(eng, inp, false, None)
}

/// multi-channel realtime entry point used after the caller has already run
/// the upstream-ordered time update. The single-channel `inp` fields still
/// supply raw udbias/slip/trop context; merge supplies channel-owned zdres lanes.
pub fn ppp_rtk_epoch_multi_after_time_update(
    eng: &mut PppRtkEngine,
    inp: &EpochInput,
    merge: &MergeEpochInput,
) {
    ppp_rtk_epoch_impl(eng, inp, false, Some(merge))
}

fn lambda_search(
    nb: usize,
    y: &[f64],
    qb: &mut [f64],
    f_out: &mut [f64],
    s_out: &mut [f64],
) -> i32 {
    // fidelity: shared LAMBDA implementation with the RTK lane
    mrtk_rtk::lambda::lambda(nb, 2, y, qb, f_out, s_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn empty_epoch_input<'a>(
        time: f64,
        varerr: &'a dyn Fn(i32, f64, i32, i32) -> f64,
    ) -> EpochInput<'a> {
        EpochInput {
            adaptive_iono: false,
            forgetion: 0.0,
            afgainion: 0.0,
            elmaskhold: 0.0,
            varholdamb: 0.0,
            partial_ar: false,
            dynamics: true,
            time_gps_s: time,
            sol_rr: [0.0; 6],
            obs: vec![DdresObs {
                sat: 1,
                sys: 1,
                y: vec![0.19, 1000.0],
                e: [0.0, 0.0, 1.0],
                azel: [0.0, 1.0],
                lam: vec![0.19],
                lock: vec![0],
                slip: vec![0],
                pbias_slip: vec![0.0],
                corr_clock_age: 0.0,
                code: Vec::new(),
            }],
            bias_obs: vec![vec![(1, 1.0, 1000.0, 0.19)]],
            slip_obs: vec![],
            tropmapf_base: vec![0.0],
            posopt: [0; 13],
            ddopt: DdresOpt {
                nf: 1,
                iono_est: false,
                trop_est: false,
                trop_estg: false,
                glomodear: 1,
                qzsmodear: 1,
                lam_carr0: 0.19,
                elmaskar: 0.0,
            },
            varerr,
            udion_params: UdionParams {
                std1: 0.0,
                prn1: 0.0,
                prnionomax: 0.0,
                adaptive: false,
                maxout: 5,
            },
            udbias_params: UdbiasParams {
                maxout: 5,
                minlock: 0,
                prn0: 0.0,
                std0: 1.0,
                modear_inst: false,
                ionoopt_iflc: false,
            },
            std2_trop: 0.0,
            prn2_trop: 0.0,
            trop_estg: false,
            stats_tconstiono: 0.0,
            thresslip: 0.05,
            elmaskar: 0.0,
            glomodear: 1,
            qzsmodear: 1,
            thresar: 3.0,
            alphaar: 4,
            thres_fix: 5.0,
            posvar_ar_gate: 0.0,
            maxinno: 1e9,
            maxinno_ext: [1e9; 5],
            minamb: 6,
            corrmat_t: 0.0,
            floatcnt: 0,
            maxobsloss_s: 0.0,
            reassemble: None,
        }
    }

    #[test]
    fn observation_gap_over_maxobsloss_resets_state_before_time_update() {
        let varerr = |_sys: i32, _el: f64, _ty: i32, _f: i32| 1.0;
        let mut inp = empty_epoch_input(401.0, &varerr);
        inp.maxobsloss_s = 90.0;
        inp.sol_rr = [100.0, 200.0, 300.0, 0.0, 0.0, 0.0];
        let mut eng = PppRtkEngine::new_dyn(1, true, false, 0);
        eng.prev_time = 100.0;
        eng.tupd_gps_s = 100.0;
        eng.x[0] = 1.0;
        ppp_rtk_time_update(&mut eng, &inp);
        assert_eq!(
            &eng.x[..3],
            &[100.0, 200.0, 300.0],
            "upstream clears x on maxobsloss, then udpos immediately reseeds position"
        );
        assert_eq!(eng.tupd_gps_s, 0.0);
    }

    #[test]
    fn maxobsloss_boundary_uses_upstream_strictly_greater_and_default() {
        let varerr = |_sys: i32, _el: f64, _ty: i32, _f: i32| 1.0;
        for (end, expect_reset) in [(400.0, false), (401.0, true)] {
            let inp = empty_epoch_input(end, &varerr);
            let mut eng = PppRtkEngine::new_dyn(1, true, false, 0);
            eng.prev_time = 100.0;
            eng.tupd_gps_s = 100.0;
            ppp_rtk_time_update(&mut eng, &inp);
            assert_eq!(
                eng.tupd_gps_s == 0.0,
                expect_reset,
                "default 300 s maxobsloss boundary at {end}"
            );
        }
    }

    #[test]
    fn pbias_retry_redetection_consumes_used_entries_and_accumulates_unused() {
        let mk = |slipcorr: f64| DdresObs {
            sat: 1,
            sys: 1,
            y: vec![0.0],
            e: [0.0; 3],
            azel: [0.0; 2],
            lam: vec![0.19],
            lock: vec![0],
            slip: vec![0],
            pbias_slip: vec![slipcorr],
            corr_clock_age: 0.0,
            code: Vec::new(),
        };
        let detected = vec![vec![-100.0]];
        let mut obs = vec![mk(0.0)];
        add_pbias_detection(&mut obs, &detected);
        assert_eq!(obs[0].pbias_slip[0], -100.0);
        // consumed by ddres: redetection restores one upstream repair quantum
        obs[0].pbias_slip[0] = 0.0;
        add_pbias_detection(&mut obs, &detected);
        assert_eq!(obs[0].pbias_slip[0], -100.0);
        // unconsumed by ddres: upstream's epoch-local work accumulates on retry
        add_pbias_detection(&mut obs, &detected);
        assert_eq!(obs[0].pbias_slip[0], -200.0);
    }

    #[test]
    fn failed_low_ns_epoch_writes_prereset_position_then_resets_state() {
        /* fidelity: upstream reaches the solution-write epilogue even when the
        measurement update is later rejected by lack of valid satellites. The
        output sees the pre-reset filter position, while the persistent state
        itself is cleared for the next epoch. */
        let nf = 1;
        let lam = 0.19;
        let es = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let obs: Vec<DdresObs> = (1..=3)
            .map(|sat| DdresObs {
                sat,
                sys: 1,
                y: vec![lam, 1000.0],
                e: es[(sat - 1) as usize],
                azel: [0.0, 1.0 - sat as f64 * 0.05],
                lam: vec![lam],
                lock: vec![10],
                slip: vec![0],
                pbias_slip: vec![0.0],
                corr_clock_age: 0.0,
                code: Vec::new(),
            })
            .collect();
        let varerr = |_sys: i32, _el: f64, _ty: i32, _f: i32| 1.0;
        let bias_obs = vec![obs
            .iter()
            .map(|o| (o.sat, (lam + 1.0) / lam, 1.0, lam))
            .collect::<Vec<_>>()];
        let seed = [6_378_137.0, 100.0, 200.0, 0.0, 0.0, 0.0];
        let inp = EpochInput {
            adaptive_iono: false,
            forgetion: 0.0,
            afgainion: 0.0,
            elmaskhold: 0.0,
            varholdamb: 0.0,
            partial_ar: false,
            dynamics: true,
            time_gps_s: 1.0,
            sol_rr: seed,
            obs: obs.clone(),
            bias_obs,
            slip_obs: vec![],
            tropmapf_base: vec![0.0; obs.len()],
            posopt: [0; 13],
            ddopt: DdresOpt {
                nf,
                iono_est: false,
                trop_est: false,
                trop_estg: false,
                glomodear: 1,
                qzsmodear: 1,
                lam_carr0: lam,
                elmaskar: 0.0,
            },
            varerr: &varerr,
            udion_params: UdionParams {
                std1: 0.0,
                prn1: 0.0,
                prnionomax: 0.0,
                adaptive: false,
                maxout: 5,
            },
            udbias_params: UdbiasParams {
                maxout: 5,
                minlock: 0,
                prn0: 0.0,
                std0: 1.0,
                modear_inst: false,
                ionoopt_iflc: false,
            },
            std2_trop: 0.0,
            prn2_trop: 0.0,
            trop_estg: false,
            stats_tconstiono: 0.0,
            thresslip: 0.05,
            elmaskar: 0.0,
            glomodear: 1,
            qzsmodear: 1,
            thresar: 3.0,
            alphaar: 4,
            thres_fix: 5.0,
            posvar_ar_gate: 0.0,
            maxinno: 1e9,
            maxinno_ext: [1e9; 5],
            minamb: 6,
            corrmat_t: 0.0,
            floatcnt: 0,
            maxobsloss_s: 0.0,
            reassemble: None,
        };
        let mut eng = PppRtkEngine::new_dyn(nf, true, false, 0);
        ppp_rtk_epoch(&mut eng, &inp);
        assert_eq!(eng.sol.stat, SOLQ_NONE);
        assert_eq!(eng.sol.ns, 3);
        assert!(
            eng.ssat.iter().any(|ssat| ssat.vs),
            "formed PPP-RTK phase DD rows mark the scalar upstream ssat.vs bit"
        );
        assert!(
            eng.x.iter().all(|v| *v == 0.0),
            "failed dynamic epoch must reset the persistent state after output write: {:?}",
            &eng.x[..6]
        );
        assert_eq!(&eng.sol.rr[..3], &seed[..3]);
    }

    #[test]
    fn maxref_retries_after_failed_snd_validation() {
        // Synthetic single-frequency lane: the prefit measurements are exactly
        // consistent, while the first nonlinear reassembly is corrupted. The
        // upstream MAXREF loop must reject that attempt, rotate the reference
        // satellites, and accept the consistent second validation instead of
        // discarding the epoch.
        let nf = 1;
        let lam = 0.19;
        let es = [
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.2],
            [0.0, -1.0, 0.2],
            [0.5, 0.5, 0.7],
        ];
        let good_obs: Vec<DdresObs> = (1..=6)
            .map(|sat| DdresObs {
                sat,
                sys: 1,
                y: vec![lam, 1000.0],
                e: es[(sat - 1) as usize],
                azel: [0.0, 1.0 - sat as f64 * 0.05],
                lam: vec![lam],
                lock: vec![10],
                slip: vec![0],
                pbias_slip: vec![0.0],
                corr_clock_age: 0.0,
                code: Vec::new(),
            })
            .collect();
        let mut bad_obs = good_obs.clone();
        for o in bad_obs.iter_mut() {
            o.y[0] += o.sat as f64 * 100.0;
        }
        let calls = RefCell::new(0usize);
        let saw_pbreset = RefCell::new(false);
        let reasm = |_: &[f64; 3], ssat: &[crate::resamb::SsatAr]| {
            if ssat.iter().any(|s| s.pbreset.iter().any(|&reset| reset)) {
                *saw_pbreset.borrow_mut() = true;
            }
            let mut c = calls.borrow_mut();
            *c += 1;
            if *c == 1 {
                bad_obs.clone()
            } else {
                good_obs.clone()
            }
        };
        let varerr = |_sys: i32, _el: f64, _ty: i32, _f: i32| 1.0;
        let bias_obs = vec![good_obs
            .iter()
            .map(|o| (o.sat, (lam + 1.0) / lam, 1.0, lam))
            .collect::<Vec<_>>()];
        let inp = EpochInput {
            adaptive_iono: false,
            forgetion: 0.0,
            afgainion: 0.0,
            elmaskhold: 0.0,
            varholdamb: 0.0,
            partial_ar: false,
            dynamics: false,
            time_gps_s: 1.0,
            sol_rr: [6_378_137.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            obs: good_obs.clone(),
            bias_obs,
            slip_obs: vec![],
            tropmapf_base: vec![0.0; good_obs.len()],
            posopt: [0; 13],
            ddopt: DdresOpt {
                nf,
                iono_est: false,
                trop_est: false,
                trop_estg: false,
                glomodear: 1,
                qzsmodear: 1,
                lam_carr0: lam,
                elmaskar: 0.0,
            },
            varerr: &varerr,
            udion_params: UdionParams {
                std1: 0.0,
                prn1: 0.0,
                prnionomax: 0.0,
                adaptive: false,
                maxout: 5,
            },
            udbias_params: UdbiasParams {
                maxout: 5,
                minlock: 0,
                prn0: 0.0,
                std0: 1.0,
                modear_inst: false,
                ionoopt_iflc: false,
            },
            std2_trop: 0.0,
            prn2_trop: 0.0,
            trop_estg: false,
            stats_tconstiono: 0.0,
            thresslip: 0.05,
            elmaskar: 0.0,
            glomodear: 1,
            qzsmodear: 1,
            thresar: 3.0,
            alphaar: 4,
            thres_fix: 5.0,
            posvar_ar_gate: 0.0,
            maxinno: 1e9,
            maxinno_ext: [1e9; 5],
            minamb: 6,
            corrmat_t: 0.0,
            floatcnt: 0,
            maxobsloss_s: 0.0,
            reassemble: Some(&reasm),
        };
        let mut eng = PppRtkEngine::new(nf, false, 0);
        /* fidelity: when rtksvr has already propagated the SPP seed geometry
        into shared ssat, PPP-RTK/AR must consume that upstream pntpos copy;
        measurement reassembly must not overwrite it with SSR-corrected azel. */
        eng.ssat[0].az = 0.222;
        eng.ssat[0].el = 0.111;
        ppp_rtk_epoch(&mut eng, &inp);
        drop(inp);
        assert_eq!(
            (eng.ssat[0].az, eng.ssat[0].el),
            (0.222, 0.111),
            "SPP-propagated shared ssat geometry remains authoritative"
        );
        assert_eq!(
            *calls.borrow(),
            2,
            "failed first validation must be retried once"
        );
        assert!(
            *saw_pbreset.borrow(),
            "nonlinear reassembly receives the transient pbreset state set by udbias/set_init_pb"
        );
        assert_ne!(
            eng.sol.stat, SOLQ_NONE,
            "second reference attempt validates"
        );
    }

    #[test]
    fn merge_channel_switch_reinitializes_phase_bias() {
        fn lane(sats: &[i32], lam: f64) -> Vec<DdresObs> {
            sats.iter()
                .map(|&sat| DdresObs {
                    sat,
                    sys: 1,
                    y: vec![lam, 1000.0],
                    e: match sat {
                        1 => [0.0, 0.0, 1.0],
                        2 => [1.0, 0.0, 0.0],
                        3 => [0.0, 1.0, 0.0],
                        4 => [-1.0, 0.0, 0.2],
                        5 => [0.0, -1.0, 0.2],
                        _ => [0.5, 0.5, 0.7],
                    },
                    azel: [0.0, 1.0 - sat as f64 * 0.05],
                    lam: vec![lam],
                    lock: vec![10],
                    slip: vec![0],
                    pbias_slip: vec![0.0],
                    corr_clock_age: 0.0,
                    code: Vec::new(),
                })
                .collect()
        }

        let nf = 1;
        let lam = 0.19;
        let all = [1, 2, 3, 4, 5, 6];
        let common = [1, 2, 3, 4, 5];
        let varerr = |_sys: i32, _el: f64, _ty: i32, _f: i32| 1.0;
        let mut eng = PppRtkEngine::new(nf, false, 0);
        let run_epoch =
            |eng: &mut PppRtkEngine, time: f64, obs0: Vec<DdresObs>, obs1: Vec<DdresObs>| {
                let union = lane(&all, lam);
                let bias_obs = vec![union
                    .iter()
                    .map(|o| (o.sat, (lam + 1.0) / lam, 1.0, lam))
                    .collect::<Vec<_>>()];
                let inp = EpochInput {
                    adaptive_iono: false,
                    forgetion: 0.0,
                    afgainion: 0.0,
                    elmaskhold: 0.0,
                    varholdamb: 0.0,
                    partial_ar: false,
                    dynamics: false,
                    time_gps_s: time,
                    sol_rr: [6_378_137.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    obs: union.clone(),
                    bias_obs,
                    slip_obs: vec![],
                    tropmapf_base: vec![0.0; union.len()],
                    posopt: [0; 13],
                    ddopt: DdresOpt {
                        nf,
                        iono_est: false,
                        trop_est: false,
                        trop_estg: false,
                        glomodear: 1,
                        qzsmodear: 1,
                        lam_carr0: lam,
                        elmaskar: 0.0,
                    },
                    varerr: &varerr,
                    udion_params: UdionParams {
                        std1: 0.0,
                        prn1: 0.0,
                        prnionomax: 0.0,
                        adaptive: false,
                        maxout: 5,
                    },
                    udbias_params: UdbiasParams {
                        maxout: 5,
                        minlock: 0,
                        prn0: 0.0,
                        std0: 1.0,
                        modear_inst: false,
                        ionoopt_iflc: false,
                    },
                    std2_trop: 0.0,
                    prn2_trop: 0.0,
                    trop_estg: false,
                    stats_tconstiono: 0.0,
                    thresslip: 0.05,
                    elmaskar: 0.0,
                    glomodear: 1,
                    qzsmodear: 1,
                    thresar: 3.0,
                    alphaar: 4,
                    thres_fix: 5.0,
                    posvar_ar_gate: 0.0,
                    maxinno: 1e9,
                    maxinno_ext: [1e9; 5],
                    minamb: 7,
                    corrmat_t: 0.0,
                    floatcnt: 0,
                    maxobsloss_s: 0.0,
                    reassemble: None,
                };
                let merge = MergeEpochInput {
                    obs_ch: vec![obs0, obs1],
                    tropmapf_base_ch: vec![vec![0.0; union.len()], vec![0.0; union.len()]],
                    rover_order: all.to_vec(),
                    mode: 1,
                    same_facility: false,
                    reassemble: None,
                };
                ppp_rtk_time_update(eng, &inp);
                ppp_rtk_epoch_multi_after_time_update(eng, &inp, &merge);
            };

        // upstream's static use_ch starts zeroed. On the first pass a channel-0
        // member therefore does not satisfy pre_use_ch != ch, even though -1 is
        // the unused marker for every later pass. Pre-seeded nonzero bias states
        // keep udbias from masking that distinction with its own initialization.
        for &sat in &all {
            let ib = eng.layout.ib(sat as usize, 0);
            eng.x[ib] = 1.0;
            eng.ssat[(sat - 1) as usize].lock[0] = 10;
        }
        run_epoch(&mut eng, 1.0, lane(&all, lam), lane(&common, lam));
        assert_eq!(
            eng.ssat[1].lock[0], 11,
            "first-pass channel-0 assignment keeps the pre-existing lock"
        );
        assert!(
            !eng.ssat[1].pbreset[0],
            "first-pass channel-0 assignment must not reinitialize the phase bias"
        );
        run_epoch(&mut eng, 2.0, lane(&common, lam), lane(&all, lam));
        assert_eq!(
            eng.ssat[1].lock[0], 1,
            "priority-channel switch resets lock before the epoch-end increment"
        );
        assert!(
            eng.ssat[1].pbreset[0],
            "priority-channel switch 0→1 must reinitialize the member phase bias"
        );
    }

    #[test]
    fn ddres_residual_status_commit_replaces_prior_pass() {
        let mut eng = PppRtkEngine::new_dyn(2, false, false, 0);
        eng.ssat[0].resp[0] = 9.0;
        eng.ssat[0].resc[1] = 8.0;
        eng.ssat[1].resp[1] = 7.0;
        commit_ddres_residual_status(&mut eng.ssat, &[(2, 0, 1.25)], &[(2, 1, -0.5)]);
        assert_eq!(eng.ssat[0].resp[0], 0.0);
        assert_eq!(eng.ssat[0].resc[1], 0.0);
        assert_eq!(eng.ssat[1].resp[0], 1.25);
        assert_eq!(eng.ssat[1].resp[1], 0.0);
        assert_eq!(eng.ssat[1].resc[1], -0.5);
    }

    #[test]
    fn residual_status_increments_rejc_only_for_frequency_validation() {
        let mut eng = PppRtkEngine::new_dyn(2, false, false, 0);
        eng.ssat[0].vsat[0] = true;
        eng.ssat[0].vsat[1] = true;
        let rt = crate::filter::ResidTestOut {
            iv: Vec::new(),
            chisq: 0.0,
            rejected_phase: vec![(0, 0), (0, 1)],
            dispersive_rej: vec![(0, 1)],
        };
        apply_residual_test_status(&mut eng, &rt);
        assert!(!eng.ssat[0].vsat[0]);
        assert!(!eng.ssat[0].vsat[1]);
        assert_eq!(eng.ssat[0].rejc[0], 0);
        assert_eq!(eng.ssat[0].rejc[1], 1);
    }
}
