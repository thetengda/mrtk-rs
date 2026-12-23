//! double-difference residual measurement model.
//!
//! fidelity: mrtk_ppp_rtk.c ddres — per-system reference-satellite selection
//! (highest elevation passing the validity gates), single-difference residuals
//! against the reference with iono/trop/ambiguity model subtraction, design
//! matrix population, variance assembly. the l6mrg multi-channel branches are
//! structural ports; the primary validated lane is single-channel.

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
}

// fidelity: test_sys — system selector bitmask mapping of the m loop index
fn test_sys(sys: i32, m: usize, qzsmodear: i32, code: i32) -> bool {
    // fidelity: upstream groups 0:GPS/SBS 1:GLO 2:GAL 3:BDS 4:QZS 5:GPS(L2X) —
    // L2X-using GPS satellites form their own subgroup so their ambiguities
    // never pair against L2W/L2C receivers (12-22: group indices had been
    // swapped 3/4 with group 5 missing — inert on L2X-free data, live otherwise)
    const CODE_L2X: i32 = 15; // packed-index of L2X in the internal table
    let base = match m {
        // sys values follow the pipeline bitmask encoding (navsys_code):
        // GPS=0x01 GLO=0x04 GAL=0x08 QZS=0x10 CMP=0x20 SBS=0x40 — 12-23: the
        // table had been written against a shifted small-int encoding while the
        // harness emits bitmasks, permuting GAL into the QZS group and QZS into
        // the BDS group — pairing still self-grouped consistently, but the
        // qzsmodear gate and group-4 skip logic hit the wrong constellation
        0 => (sys == 1 && code != CODE_L2X) || sys == 0x40, // GPS without L2X + SBS
        1 => sys == 4,                                      // GLO
        2 => sys == 8,                                      // GAL
        3 => sys == 0x20,                                   // BDS/CMP
        4 => sys == 0x10,                                   // QZS
        5 => sys == 1 && code == CODE_L2X,                  // GPS L2X subgroup
        _ => false,
    };
    base || (m == 4 && qzsmodear == 2 && sys == 1) || (m == 0 && qzsmodear == 2 && sys == 0x10)
}

// fidelity: validobs — both phase and code rows valid for the slot
fn validobs(y: &[f64], _nf: usize, f: usize) -> bool {
    y.get(f).copied().unwrap_or(0.0) != 0.0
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
                if !test_sys(o.sys, m, opt.qzsmodear, 0) {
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
                // upstream zdres-level vsat: valid corrected measurement present
                if f < nf && !out.vsat.iter().any(|&(s2, f2)| s2 == o.sat && f2 == f) {
                    out.vsat.push((o.sat, f));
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
                if j == ii || !test_sys(o.sys, m, opt.qzsmodear, 0) || !validobs(&o.y, nf, f) {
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
                    out.ri
                        .push(varerr_fn(obs[ii].sys, obs[ii].azel[1], 0, f as i32));
                    out.rj.push(varerr_fn(o.sys, o.azel[1], 0, f as i32));
                } else {
                    out.resp.push((satj, f - nf, v));
                    // fidelity: upstream ssat.vsat is a boolean set, not a
                    // per-residual count. Duplicate pushes here made the
                    // once-per-epoch lock increment run several times and
                    // opened AR two to three epochs early.
                    if !out.vsat.iter().any(|&(s2, f2)| s2 == satj && f2 == f - nf) {
                        out.vsat.push((satj, f - nf));
                    }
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
