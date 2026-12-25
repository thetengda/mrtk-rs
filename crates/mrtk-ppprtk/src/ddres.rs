//! double-difference residual measurement model.
//!
//! fidelity: mrtk_ppp_rtk.c ddres — per-system reference-satellite selection
//! (highest elevation passing the validity gates), single-difference residuals
//! against the reference with iono/trop/ambiguity model subtraction, design
//! matrix population, variance assembly. The l6mrg multi-channel branches mirror
//! upstream correction-channel ownership, reference selection, fallback and
//! load balancing; the single-channel lane is the degenerate nch=1 case.

use crate::state::StateLayout;
use crate::udstate::prectrop2;

/// one observation's resolved inputs for the residual formation
#[derive(Clone)]
pub struct DdresObs {
    pub sat: i32,
    pub sys: i32,
    /// y values per freq*2 slot: f<nf phase, f>=nf code (corrected measurements)
    pub y: Vec<f64>,
    /// line-of-sight unit vector components (e row, 3)
    pub e: [f64; 3],
    pub azel: [f64; 2],
    /// wavelengths per frequency slot
    pub lam: Vec<f64>,
    /// lock count per frequency (reference-satellite gate, upstream ddmat)
    pub lock: Vec<i32>,
    /// slip flags per frequency (bit2 = reference disqualifier)
    pub slip: Vec<u32>,
    /// first-pass phase-bias slip correction in cycles per frequency slot.
    /// Upstream zdres writes these into the epoch-local `pbslip` state; ddres
    /// consumes them only for satellites that actually enter DD residuals.
    pub pbias_slip: Vec<f64>,
    /// age of the channel clock correction at the rover epoch (seconds).
    /// Multi-channel ddres uses the upstream 5 s freshness gate; single-channel
    /// callers leave this at zero and are unaffected.
    pub corr_clock_age: f64,
    /// upstream zdres-recorded raw receiver observation code per frequency slot
    /// (OBSCODES index; zero where no valid raw phase/code pair exists)
    pub code: Vec<u8>,
}

pub struct DdresOpt {
    pub nf: usize,
    pub iono_est: bool,
    pub trop_est: bool,
    pub trop_estg: bool,
    pub glomodear: i32,
    pub qzsmodear: i32,
    /// reference frequency wavelength (GPS L1)
    pub lam_carr0: f64,
    /// AR elevation mask for reference-satellite eligibility (rad)
    pub elmaskar: f64,
}

pub struct DdresOut {
    pub v: Vec<f64>,
    pub h: Vec<Vec<f64>>,
    pub ri: Vec<f64>,
    pub rj: Vec<f64>,
    pub vflg: Vec<u32>,
    pub nb: Vec<usize>,
    /// resc/resp per sat-freq for residual statistics
    pub resc: Vec<(i32, usize, f64)>,
    pub resp: Vec<(i32, usize, f64)>,
    /// (sat, freq) slots that formed DD residuals this epoch — upstream vsat
    /// semantics: lock/outc bookkeeping keys off residual formation, not mere
    /// observation presence (12-22 upstream line-3149 evidence)
    pub vsat: Vec<(i32, usize)>,
    /// selected reference satellite per (system group, frequency/code slot),
    /// used by the upstream MAXREF validation retry to exclude prior choices
    pub refs: Vec<(usize, usize, i32)>,
    /// phase-bias slip corrections consumed while forming these residuals:
    /// (satellite, frequency, cycles). Upstream uses them only inside residual
    /// formation and then restores xp from rtk->x before filter2; the caller
    /// clears the epoch-local work copy. A later MAXREF attempt redetects the
    /// repair in zdres instead of reusing this consumed entry.
    pub pbias_applied: Vec<(i32, usize, f64)>,
    /// selected correction channel per phase slot/satellite in merge mode:
    /// (frequency slot, satellite, channel). Empty in the single-channel lane.
    pub use_ch: Vec<(usize, i32, usize)>,
    /// merge-mode phase DD rows in formation order:
    /// (system group, frequency, reference satellite, member satellite, channel).
    /// The engine needs this ordering for upstream use_ch/set_init_pb lifecycle.
    pub merge_rows: Vec<(usize, usize, i32, i32, usize)>,
}

// fidelity: upstream test_sys — system selector bitmask mapping of the m loop index
fn test_sys(sys: i32, m: usize, qzsmodear: i32, code: i32) -> bool {
    const CODE_L2X: i32 = 18; // upstream OBSCODES index of L2X
    match sys {
        0x01 => m == if code == CODE_L2X { 5 } else { 0 }, // GPS
        0x10 => m == if qzsmodear == 2 { 0 } else { 4 },   // QZS
        0x40 => m == 0,                                    // SBS
        0x04 => m == 1,                                    // GLO
        0x08 => m == 2,                                    // GAL
        0x20 => m == 3,                                    // BDS/CMP
        _ => false,
    }
}

fn obs_code(o: &DdresObs, f: usize, nf: usize) -> i32 {
    o.code.get(f % nf).copied().unwrap_or(0) as i32
}

// fidelity: validobs — a phase row must be nonzero; a code row additionally requires its matching phase row
fn validobs(y: &[f64], nf: usize, f: usize) -> bool {
    y.get(f).copied().unwrap_or(0.0) != 0.0
        && (f < nf || y.get(f - nf).copied().unwrap_or(0.0) != 0.0)
}

fn take_pbias(work: &mut [(i32, usize, f64)], sat: i32, f: usize) -> f64 {
    let Some((_, _, v)) = work.iter_mut().find(|(s2, f2, _)| *s2 == sat && *f2 == f) else {
        return 0.0;
    };
    let out = *v;
    *v = 0.0;
    out
}

/// core residual formation — single-channel lane (l6mrg off).
/// x = state vector, trop inputs precomputed per obs (m_w_base per obs).
#[allow(clippy::too_many_arguments)]
pub fn ddres_single_channel(
    layout: &StateLayout,
    x: &[f64],
    obs: &[DdresObs],
    opt: &DdresOpt,
    nx: usize,
    tropmapf_base: &[f64],
    ref_exclude: &[(usize, usize, i32)],
    varerr_fn: impl Fn(i32, f64, i32, i32) -> f64, // (sys, el, type, freq_num) -> variance; type 0 phase 1 code
) -> DdresOut {
    let nf = opt.nf;
    let mut out = DdresOut {
        v: Vec::new(),
        h: Vec::new(),
        ri: Vec::new(),
        rj: Vec::new(),
        vflg: Vec::new(),
        nb: Vec::new(),
        resc: Vec::new(),
        resp: Vec::new(),
        vsat: Vec::new(),
        refs: Vec::new(),
        pbias_applied: Vec::new(),
        use_ch: Vec::new(),
        merge_rows: Vec::new(),
    };
    let mut pbias_work: Vec<(i32, usize, f64)> = obs
        .iter()
        .flat_map(|o| {
            o.pbias_slip
                .iter()
                .enumerate()
                .map(|(f, &v)| (o.sat, f, v))
                .collect::<Vec<_>>()
        })
        .collect();
    // per-obs iono mapping + trop partials
    let pos_llh = crate::ddres::ecef2pos_min(x);
    let im: Vec<f64> = obs
        .iter()
        .map(|o| mrtk_models::atmos::ionmapf(&pos_llh, &o.azel))
        .collect();
    let tropu: Vec<(f64, [f64; 3])> = obs
        .iter()
        .enumerate()
        .map(|(k, _)| {
            prectrop2(
                tropmapf_base[k],
                &obs[k].azel,
                opt.trop_estg,
                x[layout.it()],
                x.get(layout.it() + 1).copied().unwrap_or(0.0),
                x.get(layout.it() + 2).copied().unwrap_or(0.0),
            )
        })
        .collect();
    // system loop — 0 GPS 1 GLO 2 GAL 3 QZS 4 BDS 5 other
    for m in 0..6 {
        if m == 1 && opt.glomodear == 0 {
            continue;
        }
        // fidelity-fix: upstream ddres (measurement) has NO qzsmodear skip —
        // the m==4 gate lives in ddmat (the AR ambiguity matrix) only
        // (mrtk_ppp_rtk.c:2116/2204 vs the measurement loop at :1774 which
        // carries glomodear alone). the skip wrongly removed all QZSS
        // measurements in the qzs_ar_off configuration — upstream uses them
        // as float (the check expects >=1000 valid J records, never fixed)
        // frequency loop: phase slots then code slots
        let nof2 = std::env::var("NO_F2").is_ok();
        for f in 0..nf * 2 {
            if nof2 && (f % nf) == 2 {
                continue;
            }
            if std::env::var("NO_L2").is_ok() && (f % nf) == 1 {
                continue;
            }
            let block_start = out.v.len();
            // reference selection — highest elevation valid satellite
            let mut iref: Option<usize> = None;
            for (j, o) in obs.iter().enumerate() {
                if !test_sys(o.sys, m, opt.qzsmodear, obs_code(o, f, nf)) {
                    continue;
                }
                if !validobs(&o.y, nf, f) {
                    continue;
                }
                if ref_exclude
                    .iter()
                    .any(|&(m2, f2, sat2)| m2 == m && f2 == f && sat2 == o.sat)
                {
                    continue;
                }
                // upstream ddmat reference gates — positive lock, no slip
                // bit2, above the AR elevation mask. GATED experiment (12-22):
                // upstream lock semantics require the full correction-valid
                // tracking chain which is still divergent — pinned at -minlock
                // in practice, deadlocking AR. Default off until the udbias
                // reset-path audit lands; REFGATE=1 re-enables.
                if std::env::var("REFGATE").is_ok()
                    && (o.lock.get(f % nf).copied().unwrap_or(0) <= 0
                        || (o.slip.get(f % nf).copied().unwrap_or(0) & 2) != 0
                        || o.azel[1] < opt.elmaskar)
                {
                    if std::env::var("GATEDBG").is_ok() && m == 0 && f == 0 {
                        eprintln!(
                            "gatedbg sat{} lock={} slip={} el={:.3} mask={:.3}",
                            o.sat,
                            o.lock.get(f % nf).copied().unwrap_or(0),
                            o.slip.get(f % nf).copied().unwrap_or(0),
                            o.azel[1],
                            opt.elmaskar
                        );
                    }
                    continue;
                }
                if iref.is_none() || o.azel[1] >= obs[iref.unwrap()].azel[1] {
                    iref = Some(j);
                }
            }
            let Some(ii) = iref else { continue };
            let sati = obs[ii].sat;
            out.refs.push((m, f, sati));
            let pbias_i = if f < nf {
                take_pbias(&mut pbias_work, sati, f)
            } else {
                0.0
            };
            if pbias_i != 0.0 {
                out.pbias_applied.push((sati, f, pbias_i));
            }
            let lami = obs[ii].lam.get(f % nf).copied().unwrap_or(0.0);
            // single differences against the reference
            for (j, o) in obs.iter().enumerate() {
                if j == ii
                    || !test_sys(o.sys, m, opt.qzsmodear, obs_code(o, f, nf))
                    || !validobs(&o.y, nf, f)
                {
                    continue;
                }
                let satj = o.sat;
                let lamj = o.lam.get(f % nf).copied().unwrap_or(0.0);
                // fidelity: valid_zd_sig — pbslip is consumed only after the
                // satellite pair has passed system/observation/wavelength gates.
                if lami <= 0.0 || lamj <= 0.0 {
                    continue;
                }
                let pbias_j = if f < nf {
                    take_pbias(&mut pbias_work, satj, f)
                } else {
                    0.0
                };
                if pbias_j != 0.0 {
                    out.pbias_applied.push((satj, f, pbias_j));
                }
                let yi = obs[ii].y[f];
                let yj = o.y[f];
                let mut v = yi - yj;
                let mut hi = vec![0.0f64; nx];
                for k in 0..3 {
                    hi[k] = -obs[ii].e[k] + o.e[k];
                }
                if opt.iono_est {
                    let fi = lami / opt.lam_carr0;
                    let fj = lamj / opt.lam_carr0;
                    let sign = if f < nf { -1.0 } else { 1.0 };
                    let didxi = sign * fi * fi * im[ii];
                    let didxj = sign * fj * fj * im[j];
                    v -= didxi * x[layout.ii(sati as usize)] - didxj * x[layout.ii(satj as usize)];
                    hi[layout.ii(sati as usize)] = didxi;
                    hi[layout.ii(satj as usize)] = -didxj;
                }
                if opt.trop_est {
                    let trop = tropu[ii].0 - tropu[j].0;
                    v -= trop;
                    let ntrop = if opt.trop_estg { 3 } else { 1 };
                    for k in 0..ntrop {
                        hi[layout.it() + k] = tropu[ii].1[k] - tropu[j].1[k];
                    }
                }
                if f < nf {
                    // phase — ambiguity states
                    let amb = lami
                        * (x.get(layout.ib(sati as usize, f)).copied().unwrap_or(0.0) + pbias_i)
                        - lamj
                            * (x.get(layout.ib(satj as usize, f)).copied().unwrap_or(0.0)
                                + pbias_j);
                    v -= amb;
                    if layout.ib(sati as usize, f) < nx {
                        hi[layout.ib(sati as usize, f)] = lami;
                    }
                    if layout.ib(satj as usize, f) < nx {
                        hi[layout.ib(satj as usize, f)] = -lamj;
                    }
                    if std::env::var("VDBG").is_ok() && v.abs() > 0.05 {
                        eprintln!("vdbg sat{} f{} v={:.3}", satj, f, v);
                    }
                    if std::env::var("VDBG2").is_ok() {
                        eprintln!("vdbg2 sat{} f{} sys{} v={:.3}", satj, f, obs[ii].sys, v);
                    }
                    out.resc.push((satj, f, v));
                    // fidelity: upstream marks both the reference and member
                    // satellite valid only when a phase DD residual forms.
                    for sat in [sati, satj] {
                        if !out.vsat.iter().any(|&(s2, f2)| s2 == sat && f2 == f) {
                            out.vsat.push((sat, f));
                        }
                    }
                    out.ri
                        .push(varerr_fn(obs[ii].sys, obs[ii].azel[1], 0, f as i32));
                    out.rj.push(varerr_fn(o.sys, o.azel[1], 0, f as i32));
                } else {
                    out.resp.push((satj, f - nf, v));
                    out.ri.push(varerr_fn(
                        obs[ii].sys,
                        obs[ii].azel[1],
                        1,
                        f as i32 - nf as i32,
                    ));
                    out.rj
                        .push(varerr_fn(o.sys, o.azel[1], 1, f as i32 - nf as i32));
                }
                out.v.push(v);
                out.h.push(hi);
                out.vflg.push(
                    ((sati as u32) << 16)
                        | ((satj as u32) << 8)
                        | ((if f < nf { 0u32 } else { 1 }) << 4)
                        | (f % nf) as u32,
                );
            }
            // fidelity: ddcov blocks — one per (system,freq) sharing the reference
            let cnt = out.v.len() - block_start;
            if cnt > 0 {
                out.nb.push(cnt);
            }
        }
    }
    out
}

/// per-channel zdres inputs for the upstream l6mrg merge lane.
/// `obs[ch]` and `tropmapf_base[ch]` use that channel's own observation order.
pub struct MultiChannelInput<'a> {
    pub obs: &'a [Vec<DdresObs>],
    pub tropmapf_base: &'a [Vec<f64>],
    /// upstream raw rover observation order. Correction assembly may omit
    /// invalid rows, but merge-mode ddres still scans satellites in this order.
    pub rover_order: &'a [i32],
    /// upstream prcopt.l6mrg: 0 off, 1 priority-channel merge, 2 balanced merge
    pub merge_mode: i32,
    /// upstream check_same_fac result for this epoch
    pub same_facility: bool,
    /// priority channel selected from per-channel zdres counts
    pub priority_ch: usize,
}

fn channel_obs<'a>(input: &'a MultiChannelInput<'a>, ch: usize, sat: i32) -> Option<&'a DdresObs> {
    input
        .obs
        .get(ch)
        .and_then(|obs| obs.iter().find(|o| o.sat == sat))
}

fn channel_valid(input: &MultiChannelInput, ch: usize, sat: i32, f: usize, nf: usize) -> bool {
    channel_obs(input, ch, sat).is_some_and(|o| validobs(&o.y, nf, f))
}

fn clock_age(input: &MultiChannelInput, ch: usize, sat: i32) -> f64 {
    channel_obs(input, ch, sat)
        .map(|o| o.corr_clock_age)
        .unwrap_or(f64::INFINITY)
}

fn trop_base(input: &MultiChannelInput, ch: usize, sat: i32) -> f64 {
    input
        .obs
        .get(ch)
        .and_then(|obs| obs.iter().position(|o| o.sat == sat))
        .and_then(|k| {
            input
                .tropmapf_base
                .get(ch)
                .and_then(|base| base.get(k))
                .copied()
        })
        .unwrap_or(0.0)
}

/// fidelity: upstream merge-mode ddres. Residual vectors remain channel-owned,
/// while line-of-sight/az-el arrays are shared and overwritten by the later
/// channel in zdres. The reference is preferentially common to both channels
/// when their facilities differ; same-facility channels share the correction
/// basis and each member can independently use whichever channel is valid.
#[allow(clippy::too_many_arguments)]
pub fn ddres_multi_channel(
    layout: &StateLayout,
    x: &[f64],
    input: &MultiChannelInput,
    opt: &DdresOpt,
    nx: usize,
    ref_exclude: &[(usize, usize, i32)],
    varerr_fn: impl Fn(i32, f64, i32, i32) -> f64,
) -> DdresOut {
    let nf = opt.nf;
    let nch = input.obs.len().min(2);
    let mut out = DdresOut {
        v: Vec::new(),
        h: Vec::new(),
        ri: Vec::new(),
        rj: Vec::new(),
        vflg: Vec::new(),
        nb: Vec::new(),
        resc: Vec::new(),
        resp: Vec::new(),
        vsat: Vec::new(),
        refs: Vec::new(),
        pbias_applied: Vec::new(),
        use_ch: Vec::new(),
        merge_rows: Vec::new(),
    };
    if nch == 0 {
        return out;
    }
    if nch == 1 || input.merge_mode == 0 {
        return ddres_single_channel(
            layout,
            x,
            &input.obs[0],
            opt,
            nx,
            input
                .tropmapf_base
                .first()
                .map(Vec::as_slice)
                .unwrap_or(&[]),
            ref_exclude,
            varerr_fn,
        );
    }

    /* Upstream iterates the raw rover observation order even though zdres
     * leaves zero rows for corrections that are unavailable on a channel.
     * Rust assemblers omit those rows, so the caller supplies the raw order
     * explicitly; channel rows are then appended only as a defensive fallback
     * for malformed incomplete ordering input. */
    let mut union: Vec<(i32, i32)> = Vec::new();
    for &sat in input.rover_order {
        if union.iter().any(|&(sat2, _)| sat2 == sat) {
            continue;
        }
        let Some(o) = input.obs.iter().take(nch).flatten().find(|o| o.sat == sat) else {
            continue;
        };
        union.push((sat, o.sys));
    }
    for obs in input.obs.iter().take(nch) {
        for o in obs {
            if !union.iter().any(|&(sat, _)| sat == o.sat) {
                union.push((o.sat, o.sys));
            }
        }
    }

    /* Shared zdres observation-code arrays: channel order overwrite reproduces
     * upstream clas_osr_zdres writing the same rtk->ssat.code array once per
     * channel before merge-mode ddres starts. A zero entry means that channel
     * did not newly record the slot, so the prior shared value persists. */
    let mut shared_code: Vec<Vec<u8>> = vec![Vec::new(); 512];
    for obs in input.obs.iter().take(nch) {
        for o in obs {
            let idx = o.sat as usize;
            if idx >= shared_code.len() {
                continue;
            }
            if shared_code[idx].len() < o.code.len() {
                shared_code[idx].resize(o.code.len(), 0);
            }
            for (f, &code) in o.code.iter().enumerate() {
                if code != 0 {
                    shared_code[idx][f] = code;
                }
            }
        }
    }
    let shared_obs_code = |sat: i32, f: usize, nf: usize| -> i32 {
        shared_code
            .get(sat as usize)
            .and_then(|codes| codes.get(f % nf))
            .copied()
            .unwrap_or(0) as i32
    };

    /* Shared geometry arrays: channel order overwrite reproduces upstream
     * clas_osr_zdres writing the same e/azel arrays once per channel. */
    let mut geom: Vec<Option<([f64; 3], [f64; 2])>> = vec![None; 512];
    for obs in input.obs.iter().take(nch) {
        for o in obs {
            let idx = o.sat as usize;
            if idx < geom.len() {
                geom[idx] = Some((o.e, o.azel));
            }
        }
    }
    let geom_of =
        |sat: i32| -> Option<([f64; 3], [f64; 2])> { geom.get(sat as usize).copied().flatten() };

    let mut pbias_work: Vec<Vec<(i32, usize, f64)>> = input
        .obs
        .iter()
        .take(nch)
        .map(|obs| {
            obs.iter()
                .flat_map(|o| {
                    o.pbias_slip
                        .iter()
                        .enumerate()
                        .map(|(f, &v)| (o.sat, f, v))
                        .collect::<Vec<_>>()
                })
                .collect()
        })
        .collect();
    let pos_llh = ecef2pos_min(x);
    let mut ch_sig_cnt = [0usize; 2];

    for m in 0..6 {
        if m == 1 && opt.glomodear == 0 {
            continue;
        }

        /* count same-system satellites with fresh clock corrections. Same
         * facility accepts either channel; different facilities require both. */
        let mut l = 0usize;
        for &(sat, sys) in &union {
            if !test_sys(sys, m, opt.qzsmodear, shared_obs_code(sat, 1, nf)) {
                continue;
            }
            let fresh0 = clock_age(input, 0, sat) < 5.0;
            let fresh1 = clock_age(input, 1, sat) < 5.0;
            if input.same_facility {
                if !fresh0 && !fresh1 {
                    continue;
                }
            } else if !fresh0 || !fresh1 {
                continue;
            }
            l += 1;
        }
        let fresh_ok = |ch: usize, sat: i32| l <= 1 || clock_age(input, ch, sat) < 5.0;

        for f in 0..nf * 2 {
            let block_start = out.v.len();
            let hmax = if !input.same_facility { 2 } else { 1 };
            let mut iref: Option<i32> = None;
            let mut refsatch: Option<usize> = None;
            let mut sch: Option<usize> = None;

            for h in 0..hmax {
                for &(sat, sys) in &union {
                    if !test_sys(sys, m, opt.qzsmodear, shared_obs_code(sat, f, nf)) {
                        continue;
                    }
                    if ref_exclude
                        .iter()
                        .any(|&(m2, f2, sat2)| m2 == m && f2 == f && sat2 == sat)
                    {
                        continue;
                    }
                    let mut chsel: Option<usize> = None;
                    if input.same_facility || h == 1 {
                        for ch in 0..nch {
                            if !channel_valid(input, ch, sat, f, opt.nf) || !fresh_ok(ch, sat) {
                                continue;
                            }
                            chsel = Some(ch);
                            break;
                        }
                        if chsel.is_none() {
                            continue;
                        }
                    } else {
                        if !(0..nch)
                            .all(|ch| channel_valid(input, ch, sat, f, opt.nf) && fresh_ok(ch, sat))
                        {
                            continue;
                        }
                    }
                    let Some((_, azel)) = geom_of(sat) else {
                        continue;
                    };
                    if iref.is_none()
                        || geom_of(iref.unwrap()).is_none_or(|(_, el)| azel[1] >= el[1])
                    {
                        iref = Some(sat);
                        refsatch = if input.same_facility { chsel } else { None };
                        sch = if h == 1 { chsel } else { None };
                    }
                }
                if iref.is_some() {
                    break;
                }
            }
            let Some(sati) = iref else { continue };
            out.refs.push((m, f, sati));
            if f < nf {
                out.use_ch.push((f, sati, 2));
            }

            let Some((e_i, azel_i)) = geom_of(sati) else {
                continue;
            };
            let im_i = mrtk_models::atmos::ionmapf(&pos_llh, &azel_i);
            let trop_i = prectrop2(
                (0..nch)
                    .map(|ch| trop_base(input, ch, sati))
                    .find(|v| *v != 0.0)
                    .unwrap_or(0.0),
                &azel_i,
                opt.trop_estg,
                x[layout.it()],
                x.get(layout.it() + 1).copied().unwrap_or(0.0),
                x.get(layout.it() + 2).copied().unwrap_or(0.0),
            );
            let sysi = union
                .iter()
                .find(|&&(sat, _)| sat == sati)
                .map(|&(_, sys)| sys)
                .unwrap_or(0);
            let Some(ref_obs_for_lam) = (0..nch).find_map(|ch| channel_obs(input, ch, sati)) else {
                continue;
            };
            let lami_ref = ref_obs_for_lam.lam.get(f % nf).copied().unwrap_or(0.0);

            /* Reference phase-bias slip corrections are summed over channels
             * exactly as upstream pbslip: the state vector is shared even when
             * measurements remain channel-owned. */
            let mut pbias_i = 0.0;
            if f < nf {
                for work in pbias_work.iter_mut().take(nch) {
                    let v = take_pbias(work, sati, f);
                    if v != 0.0 {
                        pbias_i += v;
                        out.pbias_applied.push((sati, f, v));
                    }
                }
            }

            for &(satj, sysj) in &union {
                if satj == sati {
                    continue;
                }

                let mut selected = if let Some(ch) = sch {
                    Some(ch)
                } else if input.merge_mode == 1 {
                    Some(input.priority_ch.min(nch - 1))
                } else {
                    Some(if ch_sig_cnt[0] <= ch_sig_cnt[1] { 0 } else { 1 })
                };

                let valid_pair = |ch: usize| -> bool {
                    if !test_sys(sysj, m, opt.qzsmodear, shared_obs_code(satj, f, nf))
                        || !channel_valid(input, ch, satj, f, opt.nf)
                    {
                        return false;
                    }
                    let Some(o) = channel_obs(input, ch, satj) else {
                        return false;
                    };
                    let lamj = o.lam.get(f % nf).copied().unwrap_or(0.0);
                    lami_ref > 0.0 && lamj > 0.0
                };
                if let Some(ch) = selected {
                    if sch.is_none() && !valid_pair(ch) {
                        let other = if ch == 1 { 0 } else { 1 };
                        selected = if valid_pair(other) { Some(other) } else { None };
                    } else if sch.is_some() && !valid_pair(ch) {
                        selected = None;
                    }
                }
                let Some(ch) = selected else { continue };
                let Some(o) = channel_obs(input, ch, satj) else {
                    continue;
                };
                let Some((e_j, azel_j)) = geom_of(satj) else {
                    continue;
                };
                let lamj = o.lam.get(f % nf).copied().unwrap_or(0.0);

                let pbias_j = if f < nf {
                    let v = take_pbias(&mut pbias_work[ch], satj, f);
                    if v != 0.0 {
                        out.pbias_applied.push((satj, f, v));
                    }
                    v
                } else {
                    0.0
                };

                /* In same-facility independent selection the reference row is
                 * read from refsatch; otherwise it belongs to the selected
                 * member channel. */
                let ref_measure_ch = refsatch.unwrap_or(ch);
                let Some(refobs) = channel_obs(input, ref_measure_ch, sati) else {
                    continue;
                };
                if !validobs(&refobs.y, nf, f) {
                    continue;
                }
                let yi = refobs.y[f];
                let yj = o.y[f];
                let mut v = yi - yj;
                let mut hi = vec![0.0f64; nx];
                for k in 0..3 {
                    hi[k] = -e_i[k] + e_j[k];
                }
                if opt.iono_est {
                    let im_j = mrtk_models::atmos::ionmapf(&pos_llh, &azel_j);
                    let fi = lami_ref / opt.lam_carr0;
                    let fj = lamj / opt.lam_carr0;
                    let sign = if f < nf { -1.0 } else { 1.0 };
                    let didxi = sign * fi * fi * im_i;
                    let didxj = sign * fj * fj * im_j;
                    v -= didxi * x[layout.ii(sati as usize)] - didxj * x[layout.ii(satj as usize)];
                    hi[layout.ii(sati as usize)] = didxi;
                    hi[layout.ii(satj as usize)] = -didxj;
                }
                if opt.trop_est {
                    let trop_j = prectrop2(
                        (0..nch)
                            .map(|c| trop_base(input, c, satj))
                            .find(|v| *v != 0.0)
                            .unwrap_or(0.0),
                        &azel_j,
                        opt.trop_estg,
                        x[layout.it()],
                        x.get(layout.it() + 1).copied().unwrap_or(0.0),
                        x.get(layout.it() + 2).copied().unwrap_or(0.0),
                    );
                    v -= trop_i.0 - trop_j.0;
                    let ntrop = if opt.trop_estg { 3 } else { 1 };
                    for k in 0..ntrop {
                        hi[layout.it() + k] = trop_i.1[k] - trop_j.1[k];
                    }
                }
                if f < nf {
                    let amb = lami_ref
                        * (x.get(layout.ib(sati as usize, f)).copied().unwrap_or(0.0) + pbias_i)
                        - lamj
                            * (x.get(layout.ib(satj as usize, f)).copied().unwrap_or(0.0)
                                + pbias_j);
                    v -= amb;
                    if layout.ib(sati as usize, f) < nx {
                        hi[layout.ib(sati as usize, f)] = lami_ref;
                    }
                    if layout.ib(satj as usize, f) < nx {
                        hi[layout.ib(satj as usize, f)] = -lamj;
                    }
                    out.resc.push((satj, f, v));
                    // fidelity: upstream marks both the reference and member
                    // satellite valid as soon as a phase DD residual forms.
                    for sat in [sati, satj] {
                        if !out.vsat.iter().any(|&(s2, f2)| s2 == sat && f2 == f) {
                            out.vsat.push((sat, f));
                        }
                    }
                    out.ri.push(varerr_fn(sysi, azel_i[1], 0, f as i32));
                    out.rj.push(varerr_fn(sysj, azel_j[1], 0, f as i32));
                    if !out.use_ch.iter().any(|&(f2, s2, _)| f2 == f && s2 == satj) {
                        out.use_ch.push((f, satj, ch));
                    }
                    out.merge_rows.push((m, f, sati, satj, ch));
                } else {
                    out.resp.push((satj, f - nf, v));
                    out.ri
                        .push(varerr_fn(sysi, azel_i[1], 1, f as i32 - nf as i32));
                    out.rj
                        .push(varerr_fn(sysj, azel_j[1], 1, f as i32 - nf as i32));
                }
                out.v.push(v);
                out.h.push(hi);
                out.vflg.push(
                    ((sati as u32) << 16)
                        | ((satj as u32) << 8)
                        | ((if f < nf { 0u32 } else { 1 }) << 4)
                        | (f % nf) as u32,
                );
                ch_sig_cnt[ch] += 1;
            }
            let cnt = out.v.len() - block_start;
            if cnt > 0 {
                out.nb.push(cnt);
            }
        }
    }
    out
}

// minimal ecef→llh for the ionosphere shell geometry — delegates to core
pub fn ecef2pos_min(x: &[f64]) -> [f64; 3] {
    mrtk_core::coord::ecef2pos(&[x[0], x[1], x[2]])
}

// fidelity: ddcov — blockwise covariance: every pair inside a block shares the
// REFERENCE variance Ri (covariance coupling), rover variance Rj diagonal only
pub fn ddcov(nb: &[usize], ri: &[f64], rj: &[f64], nv: usize) -> Vec<f64> {
    let mut r = vec![0.0f64; nv * nv];
    let mut k = 0usize;
    for &cnt in nb {
        if cnt == 0 {
            continue;
        }
        for i in 0..cnt {
            for j in 0..cnt {
                r[k + i + (k + j) * nv] = ri[k + i] + if i == j { rj[k + i] } else { 0.0 };
            }
        }
        k += cnt;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_exclusion_rotates_to_next_highest_elevation() {
        // MAXREF retry substrate: excluding the first selected reference for a
        // (system group, slot) must make the next call choose the next-highest
        // elevation valid satellite in that same group/slot.
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let mk = |sat: i32, el: f64| DdresObs {
            sat,
            sys: 1,
            y: vec![100.0 + sat as f64, 20_000_000.0 + sat as f64],
            e: [0.6, 0.6, 0.4],
            azel: [0.0, el],
            lam: vec![0.19],
            lock: vec![10],
            slip: vec![0],
            pbias_slip: vec![0.0],
            corr_clock_age: 0.0,
            code: Vec::new(),
        };
        let obs = vec![mk(1, 0.8), mk(2, 0.6), mk(3, 0.4)];
        let opt = DdresOpt {
            nf: 1,
            iono_est: false,
            trop_est: false,
            trop_estg: false,
            glomodear: 1,
            qzsmodear: 1,
            lam_carr0: 0.19,
            elmaskar: 0.0,
        };
        let varerr = |_sys: i32, _el: f64, _ty: i32, _f: i32| 1e-4;
        let first = ddres_single_channel(&layout, &x, &obs, &opt, nx, &[0.0; 3], &[], varerr);
        assert!(first.refs.contains(&(0, 0, 1)));
        let second =
            ddres_single_channel(&layout, &x, &obs, &opt, nx, &[0.0; 3], &[(0, 0, 1)], varerr);
        assert!(second.refs.contains(&(0, 0, 2)));
        assert!(!second.refs.contains(&(0, 0, 1)));
    }

    #[test]
    fn reference_without_member_rows_is_not_vsat() {
        /* fidelity: upstream sets vsat only inside phase DD residual formation.
        A valid reference candidate with no member rows is not a valid satellite. */
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let obs = vec![DdresObs {
            sat: 1,
            sys: 1,
            y: vec![100.0, 20_000_000.0],
            e: [0.6, 0.6, 0.4],
            azel: [0.0, 0.8],
            lam: vec![0.19],
            lock: vec![10],
            slip: vec![0],
            pbias_slip: vec![0.0],
            corr_clock_age: 0.0,
            code: Vec::new(),
        }];
        let opt = DdresOpt {
            nf: 1,
            iono_est: false,
            trop_est: false,
            trop_estg: false,
            glomodear: 1,
            qzsmodear: 1,
            lam_carr0: 0.19,
            elmaskar: 0.0,
        };
        let out = ddres_single_channel(
            &layout,
            &x,
            &obs,
            &opt,
            nx,
            &[0.0],
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert!(out.v.is_empty());
        assert!(
            out.vsat.is_empty(),
            "reference candidate without members must not be marked valid: {:?}",
            out.vsat
        );
    }

    #[test]
    fn pbias_slip_changes_residual_once_when_consumed() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let mk = |sat: i32, el: f64, slipcorr: f64| DdresObs {
            sat,
            sys: 1,
            y: vec![100.0, 20_000_000.0],
            e: [0.6, 0.6, 0.4],
            azel: [0.0, el],
            lam: vec![0.19],
            lock: vec![10],
            slip: vec![0],
            pbias_slip: vec![slipcorr],
            corr_clock_age: 0.0,
            code: Vec::new(),
        };
        let mut obs = vec![mk(1, 0.8, 0.0), mk(2, 0.6, 100.0)];
        let opt = DdresOpt {
            nf: 1,
            iono_est: false,
            trop_est: false,
            trop_estg: false,
            glomodear: 1,
            qzsmodear: 1,
            lam_carr0: 0.19,
            elmaskar: 0.0,
        };
        let varerr = |_sys: i32, _el: f64, _ty: i32, _f: i32| 1e-4;
        let first = ddres_single_channel(&layout, &x, &obs, &opt, nx, &[0.0; 2], &[], varerr);
        assert_eq!(first.pbias_applied, vec![(2, 0, 100.0)]);
        assert!(
            (first.v[0] - 19.0).abs() < 1e-9,
            "member +100cy appears as +19m in the reference-member residual: {}",
            first.v[0]
        );
        // fidelity: the caller clears the epoch-local entry after consumption;
        // within one ddres pass the one-shot repair cannot be applied twice.
        obs[1].pbias_slip[0] = 0.0;
        let second = ddres_single_channel(&layout, &x, &obs, &opt, nx, &[0.0; 2], &[], varerr);
        assert!(second.pbias_applied.is_empty());
        assert!(second.v[0].abs() < 1e-9);

        let obs_ref = vec![mk(1, 0.8, -100.0), mk(2, 0.6, 0.0)];
        let reference =
            ddres_single_channel(&layout, &x, &obs_ref, &opt, nx, &[0.0; 2], &[], varerr);
        assert_eq!(reference.pbias_applied, vec![(1, 0, -100.0)]);
        assert!(
            (reference.v[0] - 19.0).abs() < 1e-9,
            "reference -100cy also appears as +19m in the reference-member residual: {}",
            reference.v[0]
        );
    }

    #[test]
    fn gps_l2x_forms_its_own_upstream_dd_group() {
        /* fidelity: upstream test_sys puts GPS L2X (OBSCODES 18) in group 5,
         * not the L2W/L2C group 0. With one L2W satellite and two L2X satellites,
         * the only phase DD row is therefore inside group 5. */
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let mkcoded = |sat: i32, el: f64, phase: f64, code: u8| DdresObs {
            sat,
            sys: 1,
            y: vec![phase, 20_000_000.0],
            e,
            azel: [0.0, el],
            lam: vec![0.19],
            lock: vec![10],
            slip: vec![0],
            pbias_slip: vec![0.0],
            corr_clock_age: 0.0,
            code: vec![code],
        };
        let obs = vec![
            mkcoded(1, 0.9, 100.0, 20),
            mkcoded(2, 0.8, 200.0, 18),
            mkcoded(3, 0.7, 300.0, 18),
        ];
        let opt = DdresOpt {
            nf: 1,
            iono_est: false,
            trop_est: false,
            trop_estg: false,
            glomodear: 1,
            qzsmodear: 1,
            lam_carr0: 0.19,
            elmaskar: 0.0,
        };
        let out = ddres_single_channel(
            &layout,
            &x,
            &obs,
            &opt,
            nx,
            &[0.0; 3],
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert!(out.refs.contains(&(5, 0, 2)), "refs={:?}", out.refs);
        assert_eq!(out.vflg.len(), 2, "vflg={:x?}", out.vflg);
        assert!(
            out.vflg
                .iter()
                .all(|fl| ((fl >> 16) & 0xff) == 2 && ((fl >> 8) & 0xff) == 3),
            "the only reference-member rows are inside the L2X group: {:x?}",
            out.vflg
        );
        assert_eq!(out.vsat, vec![(2, 0), (3, 0)]);
    }

    fn multi_mk(sat: i32, el: f64, phase_y: f64, e: [f64; 3]) -> DdresObs {
        DdresObs {
            sat,
            sys: 1,
            y: vec![phase_y, 20_000_000.0],
            e,
            azel: [0.0, el],
            lam: vec![0.19],
            lock: vec![10],
            slip: vec![0],
            pbias_slip: vec![0.0],
            corr_clock_age: 0.0,
            code: Vec::new(),
        }
    }

    fn multi_opt() -> DdresOpt {
        DdresOpt {
            nf: 1,
            iono_est: false,
            trop_est: false,
            trop_estg: false,
            glomodear: 1,
            qzsmodear: 1,
            lam_carr0: 0.19,
            elmaskar: 0.0,
        }
    }

    #[test]
    fn merge_gps_l2x_uses_shared_zdres_code_grouping() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let mkcoded = |sat: i32, el: f64, phase: f64, code: u8| {
            let mut o = multi_mk(sat, el, phase, e);
            o.code = vec![code];
            o
        };
        let ch0 = vec![
            mkcoded(1, 0.9, 100.0, 20),
            mkcoded(2, 0.8, 200.0, 18),
            mkcoded(3, 0.7, 300.0, 18),
        ];
        let ch1 = ch0.clone();
        let rover_order = [1, 2, 3];
        let input = MultiChannelInput {
            obs: &[ch0, ch1],
            tropmapf_base: &[vec![0.0; 3], vec![0.0; 3]],
            rover_order: &rover_order,
            merge_mode: 1,
            same_facility: true,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert_eq!(out.vflg.len(), 2, "vflg={:x?}", out.vflg);
        assert!(
            out.vflg
                .iter()
                .all(|fl| ((fl >> 16) & 0xff) == 2 && ((fl >> 8) & 0xff) == 3),
            "the only reference-member rows are inside the L2X group: {:x?}",
            out.vflg
        );
    }

    #[test]
    fn merge_union_scan_follows_rover_observation_order() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let ch0 = vec![multi_mk(1, 0.8, 100.0, e), multi_mk(3, 0.8, 300.0, e)];
        let ch1 = vec![multi_mk(2, 0.8, 200.0, e), multi_mk(3, 0.8, 300.0, e)];
        let rover_order = [1, 2, 3];
        let input = MultiChannelInput {
            obs: &[ch0, ch1],
            tropmapf_base: &[vec![0.0, 0.0], vec![0.0, 0.0]],
            rover_order: &rover_order,
            merge_mode: 1,
            same_facility: true,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert!(
            out.refs.iter().all(|&(_, _, sat)| sat == 3),
            "equal-elevation ties scan upstream's raw rover order [1,2,3], not channel-append order [1,3,2]: {:?}",
            out.refs
        );
    }

    #[test]
    fn merge_member_rows_follow_rover_observation_order() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let ch0 = vec![
            multi_mk(1, 0.9, 100.0, e),
            multi_mk(3, 0.7, 300.0, e),
            multi_mk(4, 0.6, 400.0, e),
        ];
        let ch1 = vec![
            multi_mk(1, 0.9, 100.0, e),
            multi_mk(2, 0.8, 200.0, e),
            multi_mk(4, 0.6, 400.0, e),
        ];
        let rover_order = [1, 2, 3, 4];
        let input = MultiChannelInput {
            obs: &[ch0, ch1],
            tropmapf_base: &[vec![0.0; 3], vec![0.0; 3]],
            rover_order: &rover_order,
            merge_mode: 1,
            same_facility: true,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        let phase_members = out
            .merge_rows
            .iter()
            .filter(|&&(_, f, _, _, _)| f == 0)
            .map(|&(_, _, _, satj, _)| satj)
            .collect::<Vec<_>>();
        assert_eq!(
            phase_members,
            vec![2, 3, 4],
            "member rows follow upstream raw rover order, not channel-append order [3,4,2]"
        );
    }

    #[test]
    fn merge_priority_channel_falls_back_for_member_measurement() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let mut ch0_sat2 = multi_mk(2, 0.6, 0.0, e);
        ch0_sat2.y[0] = 0.0;
        let ch0 = vec![multi_mk(1, 0.8, 100.0, e), ch0_sat2];
        let ch1 = vec![multi_mk(1, 0.8, 102.0, e), multi_mk(2, 0.6, 130.0, e)];
        let input = MultiChannelInput {
            obs: &[ch0, ch1],
            tropmapf_base: &[vec![0.0, 0.0], vec![0.0, 0.0]],
            rover_order: &[1, 2],
            merge_mode: 1,
            same_facility: false,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert_eq!(
            out.resc.len(),
            1,
            "one member phase residual forms through fallback"
        );
        assert!(
            (out.v[0] + 28.0).abs() < 1e-9,
            "a common reference is reread on the selected member channel: {}",
            out.v[0]
        );
        assert!(out.use_ch.contains(&(0, 2, 1)), "use_ch {:?}", out.use_ch);
    }

    #[test]
    fn merge_single_channel_reference_restricts_the_whole_difference() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let mut ch0_ref = multi_mk(1, 0.8, 0.0, e);
        ch0_ref.y[0] = 0.0;
        let mut ch0_member = multi_mk(2, 0.6, 110.0, e);
        ch0_member.y[0] = 0.0;
        let ch0 = vec![ch0_ref, ch0_member];
        let ch1 = vec![multi_mk(1, 0.8, 102.0, e), multi_mk(2, 0.6, 132.0, e)];
        let input = MultiChannelInput {
            obs: &[ch0, ch1],
            tropmapf_base: &[vec![0.0, 0.0], vec![0.0, 0.0]],
            rover_order: &[1, 2],
            merge_mode: 1,
            same_facility: false,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert_eq!(out.resc.len(), 1);
        assert!(
            (out.v[0] + 30.0).abs() < 1e-9,
            "reference valid only on ch1 forces ch1 member residual: {}",
            out.v[0]
        );
        assert!(out.use_ch.contains(&(0, 2, 1)), "use_ch {:?}", out.use_ch);
    }

    #[test]
    fn merge_geometry_is_the_shared_later_channel_overwrite() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e0 = [0.6, 0.6, 0.4];
        let e1 = [0.2, 0.2, 0.9];
        let ch0 = vec![multi_mk(1, 0.8, 100.0, e0), multi_mk(2, 0.6, 130.0, e0)];
        let ch1 = vec![multi_mk(1, 0.8, 102.0, e1), multi_mk(2, 0.6, 132.0, e1)];
        let input = MultiChannelInput {
            obs: &[ch0, ch1],
            tropmapf_base: &[vec![0.0, 0.0], vec![0.0, 0.0]],
            rover_order: &[1, 2],
            merge_mode: 1,
            same_facility: true,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert_eq!(out.resc.len(), 1);
        let hrow = &out.h[0];
        assert!(
            (hrow[0] - 0.0).abs() < 1e-12 && (hrow[1] - 0.0).abs() < 1e-12,
            "same shared e for ref/member cancels x/y exactly in this synthetic pair: {:?}",
            &hrow[..3]
        );
        assert!(
            (hrow[2] - 0.0).abs() < 1e-12,
            "z cancels too when both use the later-channel shared geometry: {:?}",
            &hrow[..3]
        );
    }

    #[test]
    fn merge_balanced_mode_alternates_channels_by_residual_count() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let sats = vec![
            multi_mk(1, 0.9, 100.0, e),
            multi_mk(2, 0.8, 110.0, e),
            multi_mk(3, 0.7, 120.0, e),
            multi_mk(4, 0.6, 130.0, e),
        ];
        let input = MultiChannelInput {
            obs: &[sats.clone(), sats],
            tropmapf_base: &[vec![0.0; 4], vec![0.0; 4]],
            rover_order: &[1, 2, 3, 4],
            merge_mode: 2,
            same_facility: true,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        let phase_choice = |sat| {
            out.use_ch
                .iter()
                .find(|&&(f, s, _)| f == 0 && s == sat)
                .map(|&(_, _, ch)| ch)
        };
        assert_eq!(phase_choice(2), Some(0), "use_ch {:?}", out.use_ch);
        assert_eq!(phase_choice(3), Some(1), "use_ch {:?}", out.use_ch);
        assert_eq!(phase_choice(4), Some(0), "use_ch {:?}", out.use_ch);
    }

    #[test]
    fn merge_common_reference_requires_fresh_clocks_on_both_channels() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let mk_age = |sat: i32, el: f64, age: f64| {
            let mut o = multi_mk(sat, el, 100.0 + sat as f64, e);
            o.corr_clock_age = age;
            o
        };
        let ch0 = vec![
            mk_age(1, 0.9, 6.0),
            mk_age(2, 0.8, 0.0),
            mk_age(3, 0.7, 0.0),
        ];
        let ch1 = vec![
            mk_age(1, 0.9, 0.0),
            mk_age(2, 0.8, 0.0),
            mk_age(3, 0.7, 0.0),
        ];
        let input = MultiChannelInput {
            obs: &[ch0, ch1],
            tropmapf_base: &[vec![0.0; 3], vec![0.0; 3]],
            rover_order: &[1, 2, 3],
            merge_mode: 1,
            same_facility: false,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert!(
            out.refs.contains(&(0, 0, 2)),
            "stale ch0 clock disqualifies high-elevation common reference: {:?}",
            out.refs
        );
        assert!(
            !out.refs.contains(&(0, 0, 1)),
            "stale high-elevation satellite must not become the common reference: {:?}",
            out.refs
        );
    }

    #[test]
    fn merge_phase_residual_marks_reference_and_member_vsat() {
        let layout = StateLayout::new(1, false, false, 0);
        let nx = layout.nx();
        let mut x = vec![0.0; nx];
        x[0] = 6_000_000.0;
        let e = [0.6, 0.6, 0.4];
        let ch = vec![multi_mk(1, 0.8, 100.0, e), multi_mk(2, 0.6, 130.0, e)];
        let input = MultiChannelInput {
            obs: &[ch.clone(), ch],
            tropmapf_base: &[vec![0.0, 0.0], vec![0.0, 0.0]],
            rover_order: &[1, 2],
            merge_mode: 1,
            same_facility: true,
            priority_ch: 0,
        };
        let out = ddres_multi_channel(
            &layout,
            &x,
            &input,
            &multi_opt(),
            nx,
            &[],
            |_sys, _el, _ty, _f| 1e-4,
        );
        assert!(
            out.vsat.contains(&(1, 0)),
            "upstream marks the phase reference valid too: {:?}",
            out.vsat
        );
        assert!(
            out.vsat.contains(&(2, 0)),
            "upstream marks the phase member valid: {:?}",
            out.vsat
        );
    }

    #[test]
    fn ddcov_shares_reference_variance() {
        // one block of two measurements: ref var 0.1, rover var 0.2/0.3
        let nb = vec![2usize];
        let ri = vec![0.1, 0.1];
        let rj = vec![0.2, 0.3];
        let r = ddcov(&nb, &ri, &rj, 2);
        assert!((r[0] - 0.3).abs() < 1e-12, "diag 0.1+0.2");
        assert!((r[1] - 0.1).abs() < 1e-12, "offdiag shared ref var only");
        assert!((r[2] - 0.1).abs() < 1e-12);
        assert!((r[3] - 0.4).abs() < 1e-12, "diag 0.1+0.3");
    }
}
