//! engine state + per-epoch orchestration.
//!
//! fidelity: mrtk_ppp_rtk.c ppp_rtk_pos — the per-epoch filter cycle:
//! time update → correction retrieval → satellite positions → measurement
//! update (niter × MAXREF nested refinement with two-stage filtering) →
//! ambiguity resolution → solution write. CLAS-facing integration points
//! (bank retrieval, grid selection, zdres correction) are wired through the
//! mrtk-clas crate.

use crate::state::StateLayout;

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
                    sys: 0,
                    lock: vec![0; nf.max(3)],
                    slip: vec![0; nf.max(3)],
                    pbreset: vec![false; nf.max(3)],
                    vsat: vec![false; nf.max(3)],
                    el: 0.0,
                    fix: vec![0; nf.max(2)],
                    outc: vec![0u32; nf.max(3)],
                })
                .collect(),
            sol: Solution {
                stat: SOLQ_NONE,
                rr: [0.0; 6],
                ratio: 0.0,
                ns: 0,
                age: 0.0,
                refid: 0,
            },
            float_count: 0,
            floatcnt_reset: false,
            excsat: 0,
            corr_since: vec![0.0; 300],
            prev_time: 0.0,
        }
    }
}

use crate::ddres::{ddres_single_channel, DdresObs, DdresOpt};
use crate::filter::filter2_update;
use crate::resamb::{ddmat, resamb_assemble, resamb_validate};
use crate::udstate::{udbias, udion, udpos, udtrop, SsatBias, UdbiasParams, UdionParams};

/// per-epoch inputs the caller (integration layer) must resolve
/// geometric reassembly closure: maps an updated receiver position to freshly assembled measurements
pub type ReassembleFn<'a> = &'a dyn Fn(&[f64; 3]) -> Vec<DdresObs>;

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
    /// upstream SND-pass reassembly: rebuild measurement residuals with the
    /// post-update receiver position (fidelity: zdres recompute on xp). The
    /// callback captures the harness correction context; geometric terms
    /// (range/los/azel) are recomputed exactly
    pub reassemble: Option<ReassembleFn<'a>>,
}

/// one epoch of the PPP-RTK filter — time update, measurement update, AR.
/// fidelity: ppp_rtk_pos single-channel core flow (l6mrg scaffolding excluded
/// until the multi-channel lane is validated)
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

/// fidelity: upstream TRD-pass fixed-solution validation. Recompute nonlinear
/// DD residuals at the fixed state xa, keep the original H with the posterior
/// float covariance, and run the same residual_test chi accounting as filter2
/// stage 2. Returns the chi and carrier slots rejected by that validation.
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
) -> Option<(f64, Vec<(usize, usize)>)> {
    let rr = [xa[0], xa[1], xa[2]];
    let obsfix = reassemble(&rr);
    let nx = layout.nx();
    let outfix = ddres_single_channel(layout, xa, &obsfix, ddopt, nx, tropmapf_base, &[], varerr);
    let nv = outfix.v.len();
    if nv != base_vflg.len() || outfix.vflg != base_vflg {
        return None;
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
            ssat.get(sat)
                .and_then(|sb| sb.vsat.get(freq))
                .copied()
                .unwrap_or(false)
        },
    );
    Some((rt.chisq, rt.rejected_phase))
}

pub fn ppp_rtk_time_update(eng: &mut PppRtkEngine, inp: &EpochInput) -> bool {
    let nx = eng.layout.nx();
    let tt = if eng.prev_time == 0.0 {
        0.0
    } else {
        inp.time_gps_s - eng.prev_time
    };
    eng.tt = tt;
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
            // fidelity: clas_osr_selfreqpair — GPS/QZS use slot1 as the
            // second frequency, Galileo slot2. Frequency zero always
            // participates; nominal-but-unselected wavelengths (notably GPS
            // slot2/L5) must not keep the shared ionosphere state in permanent
            // outage reset.
            let pairmask = if o.sys == 8 { 2usize } else { 1usize };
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

fn ppp_rtk_epoch_impl(eng: &mut PppRtkEngine, inp: &EpochInput, run_time_update: bool) {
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
    // formation so the reference-satellite gates see real lock counts
    let mut obs_decorated: Vec<DdresObs> = inp.obs.to_vec();
    for o in obs_decorated.iter_mut() {
        let si = (o.sat - 1) as usize;
        if si < eng.ssat.len() {
            o.lock = eng.ssat[si].lock.clone();
            o.slip = eng.ssat[si].slip.clone();
        }
    }
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240060.0).contains(&inp.time_gps_s) {
        eprintln!("vsatdbg t={:.0} nvsat={}", inp.time_gps_s, 0);
    }
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240060.0).contains(&inp.time_gps_s) {
        for o in obs_decorated.iter().take(6) {
            let si = (o.sat - 1) as usize;
            eprintln!(
                "lockdbg t={:.0} sat{} lock={:?} slip={:?}",
                inp.time_gps_s, o.sat, eng.ssat[si].lock, eng.ssat[si].slip
            );
        }
    }
    // ---- measurement update (single refinement pass of the upstream niter loop)
    let out = ddres_single_channel(
        &eng.layout,
        &eng.x,
        &obs_decorated,
        &inp.ddopt,
        nx,
        &inp.tropmapf_base,
        &[],
        inp.varerr,
    );
    if std::env::var("RESID_DEBUG").is_ok() && (inp.time_gps_s - 1566922200.0).abs() < 1.5 {
        for &(sat, f, r) in out.resp.iter().chain(out.resc.iter()) {
            eprintln!("resid231000 sat{} f{} r={:.4}", sat, f, r);
        }
    }
    if std::env::var("RESP_DUMP").is_ok() {
        // unified-theory comparison probe — upstream $SAT steady-state phase
        // residuals median ~0.15 units; distribution divergence exposes the
        // correction-quality gap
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
    if out.v.is_empty() {
        eng.sol.stat = SOLQ_NONE;
        return;
    }
    // flatten H column-major
    let nv = out.v.len();
    let mut h = vec![0.0f64; nx * nv];
    for (col, row) in out.h.iter().enumerate() {
        for (r, &val) in row.iter().enumerate() {
            h[r + col * nx] = val;
        }
    }
    if std::env::var("SD_DEBUG").is_ok()
        && inp.time_gps_s > 1566923791.0
        && inp.time_gps_s < 1566923792.5
    {
        for i in 0..nv {
            let fl = out.vflg[i];
            eprintln!(
                "sd[{i}] sati={} satj={} ty={} f={} v={:.3}",
                (fl >> 16) & 0xFF,
                (fl >> 8) & 0xFF,
                (fl >> 4) & 0xF,
                fl & 0xF,
                out.v[i]
            );
        }
    }
    // experiment: freeze position states by zeroing their H columns — if
    // residuals then stay small the model is consistent and the fault is in
    // the gain/weighting chain; if they grow the model itself is inconsistent
    if std::env::var("V_TREND").is_ok() {
        let meanv: f64 = out.v.iter().map(|x| x.abs()).sum::<f64>() / out.v.len().max(1) as f64;
        eprintln!(
            "vtrend t={:.0} nv={} meanv={meanv:.2} x0={:.2}",
            inp.time_gps_s,
            out.v.len(),
            eng.x[0]
        );
    }
    // fidelity: upstream ddres marks vsat as soon as a DD residual is formed,
    // before residual_test/filter2 reads and possibly clears it. Lock/outc are
    // still updated later and only for slots whose validity survives rejection.
    for &(sat, f) in &out.vsat {
        let si = (sat - 1) as usize;
        if si < eng.ssat.len() && f < eng.ssat[si].vsat.len() {
            eng.ssat[si].vsat[f] = true;
        }
    }
    let r = crate::ddres::ddcov(&out.nb, &out.ri, &out.rj, nv);
    // fidelity: filter2 — residual-test rejection before the update; the
    // accepted subset rebuilds v/H/R and only those rows enter the gain
    // fidelity: innovation gates use the full Q = H'·P·H + R — at startup the
    // state covariance dominates and the gates are permissive, tightening as
    // the filter converges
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
    // fidelity-candidate: residual_test is invoked per validation pass — the
    // final pass can have cnt<=np yielding exactly 0.0 and erasing the
    // informative chi — keep the largest pass value (upstream validates the
    // richest measurement pass)
    if rt.chisq > 0.0 {
        eng.chisq = rt.chisq;
    }
    if std::env::var("REJ_DEBUG").is_ok() && (inp.time_gps_s - 1566921620.0) as i64 % 200 == 100 {
        eprintln!(
            "rej ep t={:.0} rejected={} accepted={}",
            inp.time_gps_s,
            rt.rejected_phase.len(),
            rt.iv.len()
        );
    }
    eng.last_rejected = rt.rejected_phase.clone();
    for &(si, fr) in &rt.rejected_phase {
        if si < eng.ssat.len() && fr < eng.ssat[si].vsat.len() {
            eng.ssat[si].vsat[fr] = false;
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
    let (v_acc, h_acc, r_acc) = crate::filter::select_rows(&out.v, &h, &r, &rt.iv, nx, nv);
    let kacc = rt.iv.len();
    if kacc == 0 {
        eng.sol.stat = SOLQ_NONE;
        return;
    }
    if std::env::var("ROWSCAN").is_ok() {
        // per-satellite DD row participation — decisive iono-freeze audit:
        // count rows in which each satellite's iono coefficient is nonzero
        let mut counts: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        let layout = &eng.layout;
        for row in 0..kacc {
            for si in 0..60usize {
                let ii = layout.ii(si + 1);
                if ii < nx && h_acc[ii + row * nx].abs() > 1e-12 {
                    *counts.entry(si + 1).or_insert(0) += 1;
                }
            }
        }
        let mut keys: Vec<usize> = counts.keys().copied().collect();
        keys.sort();
        let dump: Vec<String> = keys
            .iter()
            .map(|k| format!("s{}:{}", k, counts[k]))
            .collect();
        eprintln!("rowscan t={:.0} {}", inp.time_gps_s, dump.join(" "));
    }
    let upd = match filter2_update(&eng.x, &eng.p, &h_acc, &v_acc, &r_acc, nx, kacc) {
        Some(u) => u,
        None => {
            if std::env::var("PPRTK_DEBUG").is_ok() {
                eprintln!("filter2 singular at t={:.1}", inp.time_gps_s);
            }
            eng.sol.stat = SOLQ_NONE;
            return;
        }
    };
    let x_pre_update = eng.x.clone();
    // fidelity: adaptive ionosphere process noise (IONOOPT_EST_ADPT) —
    // vd = K·v is exactly the state correction xp-x; Qp[j,j]=vd[j]^2 feeds the
    // forgetting-factor recursion Q = forgetion·Q + (1-forgetion)·afgainion²·Qp
    // (upstream ppp_rtk_pos epilogue, conf iono_forgetting=0.3 iono_gain=3.0)
    if inp.adaptive_iono && eng.layout.ni > 0 {
        // fidelity: upstream applies the recursion only to the epoch's
        // OBSERVED satellites — unobserved states keep their Q un-decayed
        for o in inp.obs.iter() {
            let j = eng.layout.ii(o.sat as usize);
            if j < nx {
                let vd = upd.xp[j] - eng.x[j];
                let qp = vd * vd;
                let qq = eng.q[j + j * nx];
                eng.q[j + j * nx] =
                    inp.forgetion * qq + (1.0 - inp.forgetion) * inp.afgainion * inp.afgainion * qp;
                if std::env::var("ADPT_DEBUG").is_ok() && inp.time_gps_s % 500.0 < 1.0 {
                    eprintln!(
                        "ADPTDBG t={:.0} sat={} vd={:.5} q={:.6}",
                        inp.time_gps_s,
                        o.sat,
                        vd,
                        eng.q[j + j * nx]
                    );
                }
            }
        }
    }
    let pre_x = eng.x.clone();
    let pre_p = eng.p.clone();
    let moved = ((upd.xp[0] - pre_x[0]).powi(2)
        + (upd.xp[1] - pre_x[1]).powi(2)
        + (upd.xp[2] - pre_x[2]).powi(2))
    .sqrt();
    eng.x = upd.xp;
    eng.p = upd.pp;
    // fidelity: upstream SND pass — reassemble measurements with the updated
    // position and apply the corrective second update (re-linearization at the
    // improved linearization point). upstream iterates this per niter×MAXREF
    // re-linearization benefit scales with the position correction magnitude —
    // for a static receiver the converged-epoch movement is mm-scale and the
    // second pass is wasted compute; gate on a 1cm movement threshold
    if let Some(re) = inp.reassemble {
        if moved < 0.01 {
            // converged — skip the redundant reassembly
        } else {
            let rr_now = [eng.x[0], eng.x[1], eng.x[2]];
            let obs2 = re(&rr_now);
            if obs2.len() >= inp.minamb {
                let out2 = ddres_single_channel(
                    &eng.layout,
                    &eng.x,
                    &obs2,
                    &inp.ddopt,
                    nx,
                    &inp.tropmapf_base,
                    &[],
                    inp.varerr,
                );
                let nv2 = out2.v.len();
                if nv2 > 0 {
                    let mut h2: Vec<f64> = vec![0.0; nx * nv2];
                    for (col, row) in out2.h.iter().enumerate() {
                        for (rr, &val) in row.iter().enumerate() {
                            h2[rr + col * nx] = val;
                        }
                    }
                    let r2 = crate::ddres::ddcov(&out2.nb, &out2.ri, &out2.rj, nv2);
                    // fidelity: upstream TRD-pass validation chi — the
                    // REASSEMBLED residuals at the updated position ARE the
                    // postfit residuals (superseding the v−H·dx linear identity
                    // whenever the reassembly ran). carrier rows only
                    {
                        let mut vv = 0.0;
                        let mut cnt = 0usize;
                        for row in 0..nv2 {
                            let fl = out2.vflg.get(row).copied().unwrap_or(0);
                            let ty = (fl >> 4) & 0xF;
                            if ty != 0 {
                                continue;
                            }
                            let q = r2.get(row + row * nv2).copied().unwrap_or(1.0).max(1e-6);
                            vv += out2.v[row] * out2.v[row] / q;
                            cnt += 1;
                        }
                        let np = 3usize;
                        if cnt > np {
                            eng.postfit_chi = vv
                                / crate::state::CHISQR
                                    [(cnt - np - 1).min(crate::state::CHISQR.len() - 1)];
                        }
                    }
                    // fidelity: upstream recomputes residuals at the updated
                    // position only to VALIDATE the float solution. Its SND
                    // filter2(..., flg=1) returns before applying a Kalman
                    // update, so xp/Pp must not be updated a second time here.
                    if nv2 == nv && out2.vflg == out.vflg {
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
                        for &(si, fr) in &rt2.rejected_phase {
                            if si < eng.ssat.len() && fr < eng.ssat[si].vsat.len() {
                                eng.ssat[si].vsat[fr] = false;
                            }
                        }
                        if std::env::var("SNDCHI_DEBUG").is_ok() {
                            eprintln!(
                                "sndchi t={:.0} chi={:.3} acc={}",
                                inp.time_gps_s,
                                rt2.chisq,
                                rt2.iv.len()
                            );
                        }
                        if rt2.chisq >= 100.0 {
                            // upstream resets xp to the pre-update state and retries
                            // another reference; until MAXREF reference rotation is
                            // ported, the final-failure half is exact: no x/P commit.
                            eng.x = pre_x;
                            eng.p = pre_p;
                            eng.sol.stat = SOLQ_NONE;
                            return;
                        }
                    }
                    let _ = (h2, r2);
                }
            }
        }
    }
    // fidelity: upstream validation chi comes from POSTFIT residuals (TRD-pass
    // zdres recompute). linear-model exact identity: v_post = v - H·dx over the
    // accepted rows; chi normalized by the chi-square table as residual_test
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
                continue; // carrier rows only — upstream validation semantics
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
        if std::env::var("PFCHI_DEBUG").is_ok() && (inp.time_gps_s as i64) % 100 == 0 {
            eprintln!(
                "pfchi t={:.0} chi={:.3} cnt={}",
                inp.time_gps_s, eng.postfit_chi, cnt
            );
        }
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
    let mut distinct: Vec<i32> = inp.obs.iter().map(|o| o.sat).collect();
    distinct.sort();
    distinct.dedup();
    eng.sol.ns = distinct.len();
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
        eng.prev_time = inp.time_gps_s;
        return;
    }
    eng.sol.stat = SOLQ_FLOAT;
    // ---- ambiguity resolution
    eng.sol.ratio = 0.0;
    let posvar = (eng.p[0] + eng.p[1 + nx] + eng.p[2 + 2 * nx]) / 3.0;
    if inp.posvar_ar_gate <= 0.0 || posvar <= inp.posvar_ar_gate {
        for o in &inp.obs {
            eng.ssat[(o.sat - 1) as usize].sys = o.sys;
            eng.ssat[(o.sat - 1) as usize].el = o.azel[1];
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
            &eng.ssat,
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
                                &eng.ssat,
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
                    let exact = inp.reassemble.and_then(|re| {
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
                    });
                    if let Some((chi, rejected)) = exact {
                        postfix_chi = chi;
                        for (si, fr) in rejected {
                            if si < eng.ssat.len() && fr < eng.ssat[si].vsat.len() {
                                eng.ssat[si].vsat[fr] = false;
                            }
                        }
                    } else {
                        // fallback for harnesses that explicitly disable nonlinear
                        // reassembly; realtime production passes a reassembler.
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
    // experiment: upstream fix-and-hold self-reinforcement — while the fix
    // flags persist, re-apply the hold constraints each epoch even when the
    // fresh AR fails; the pinned integers keep the solution in the validated
    // region instead of letting process noise drift it out (ledger: pinning
    // dilution). REHOLD=epochs since last fix to keep reinforcing
    if eng.sol.stat != SOLQ_FIX {
        // fidelity: upstream claslib modear=fix-and-hold — the hold constraints
        // re-apply every epoch while the fix flags persist (default on;
        // NO_REHOLD disables for forensic comparison; REHOLD=n overrides window)
        let rehold_env = std::env::var("REHOLD").unwrap_or_else(|_| "30".to_string());
        if std::env::var("NO_REHOLD").is_err() {
            let window: i32 = rehold_env.parse().unwrap_or(30);
            let has_fixed_pairs = eng.ssat.iter().any(|ss| ss.fix.iter().any(|&f| f >= 2));
            let xa_valid = eng.xa.first().copied().unwrap_or(0.0).abs() > 1.0;
            if window > 0 && has_fixed_pairs && xa_valid && eng.float_count <= window as usize {
                let xa_copy = eng.xa.clone();
                let layout_ref = &eng.layout;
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
                );
                if nheld > 0 {
                    eng.x = x_vec;
                    eng.p = p_vec;
                    if std::env::var("HOLD_DEBUG").is_ok() {
                        eprintln!("rehold nheld={}", nheld);
                    }
                }
            }
        }
    }
    if std::env::var("LOCKDBG").is_ok() && (1749240050.0..1749240053.0).contains(&inp.time_gps_s) {
        eprintln!(
            "endep t={:.0} sat8 lock={:?}",
            inp.time_gps_s, eng.ssat[7].lock
        );
    }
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
    ppp_rtk_epoch_impl(eng, inp, true)
}

/// measurement/AR half of one epoch after `ppp_rtk_time_update` has already
/// run. Realtime PPP-RTK needs this split because upstream performs the time
/// update before correction retrieval and measurement assembly.
pub fn ppp_rtk_epoch_after_time_update(eng: &mut PppRtkEngine, inp: &EpochInput) {
    ppp_rtk_epoch_impl(eng, inp, false)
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
