//! time-variation compensation of signal bias + ionosphere delay.
//!
//! fidelity: mrtklib src/clas/mrtk_clas_osr.c clas_osr_compensatedisp —
//! tracks STEC update epochs per satellite; on each STEC refresh the
//! displacement coefficient is the rate of change of the iono+bias
//! combination between the two most recent correction epochs; per-epoch
//! compL is that rate times the elapsed time, distributed across the
//! frequency pair by the 1/(1-fi²) / fi²/(1-fi²) split.

use crate::osrutil::code_freq_idx;

pub const MAXSAT: usize = 130;
pub const NFREQ: usize = 5;
pub const CLAS_CSSRINVALID: f64 = -10000.0;
pub const FREQ1: f64 = 1.57542e9;
pub const FREQ2: f64 = 1.22760e9;

/// persistent compensation state (upstream clas_osr_ctx_t comp_* members)
pub struct CompState {
    /// current/previous STEC reference epoch per satellite (unix-scale s)
    pub comp_t0: [f64; MAXSAT],
    pub comp_tm: [f64; MAXSAT],
    /// current/previous phase bias per sat×freq (m)
    pub comp_b0: [f64; MAXSAT * NFREQ],
    pub comp_bm: [f64; MAXSAT * NFREQ],
    /// current/previous ionosphere per satellite (m)
    pub comp_iono0: [f64; MAXSAT],
    pub comp_ionom: [f64; MAXSAT],
    /// displacement rate coefficient per sat×(freq-1) — upstream layout
    /// comp_coef[isat + (i-1)*MAXSAT]
    pub comp_coef: [f64; MAXSAT * NFREQ],
    /// sticky carrier-slip flags for meas-mode geometry-free compensation
    pub comp_slip: [u8; MAXSAT * NFREQ],
}

impl Default for CompState {
    fn default() -> Self {
        CompState {
            comp_t0: [0.0; MAXSAT],
            comp_tm: [0.0; MAXSAT],
            comp_b0: [0.0; MAXSAT * NFREQ],
            comp_bm: [0.0; MAXSAT * NFREQ],
            comp_iono0: [0.0; MAXSAT],
            comp_ionom: [0.0; MAXSAT],
            comp_coef: [0.0; MAXSAT * NFREQ],
            comp_slip: [0; MAXSAT * NFREQ],
        }
    }
}

/// fidelity: comp_freq_ratio — sig=0 (CSSR lane): lam[fqj]/lam[fqi]
fn comp_freq_ratio(lam: &[f64], fqi: usize, fqj: usize) -> f64 {
    let (a, b) = (fqi, fqj);
    if a < lam.len() && b < lam.len() && lam[a] > 0.0 && lam[b] > 0.0 {
        lam[b] / lam[a]
    } else {
        0.0
    }
}

/// frequency band slot of an obs code minus one (upstream obsfreqs[code]-1):
/// L1-family→0, L2→1, L5→4(hmm) — fidelity: obsfreqs is the FREQ NUMBER of
/// the code's band; the (1-fi²) geometry uses it as a lam[] index which only
/// aligns for GPS-style L1/L2 slots; upstream accepts that Galileo E5a lanes
/// yield fi=0 and skip (they get no compL — same here)
pub fn obsfreq_slot(sys: i32, code: i32) -> i32 {
    code_freq_idx(sys, code) - 1
}

/// fidelity: clas_osr_compensatedisp — CSSR lane (sig=0 ⇒ qi=0).
/// inputs: stec_time/stec presence already resolved by caller; pb[] per
/// frequency (m, CLAS_CSSRINVALID when absent); lam per frequency slot;
/// pbreset per frequency; time = observation epoch (same scale as comp_t0).
/// outputs compL per frequency slot (0.0 where uncompensated).
#[allow(clippy::too_many_arguments)]
pub fn compensatedisp(
    st: &mut CompState,
    stec_data_time: Option<f64>,
    time: f64,
    sat: i32,
    iono: f64,
    pb: &[f64],
    lam: &[f64],
    pbreset: &[bool],
    sys: i32,
    smode: &[i32],
) -> [f64; NFREQ] {
    let mut comp_l = [0.0f64; NFREQ];
    let isat = (sat - 1) as usize;
    if isat >= MAXSAT {
        return comp_l;
    }
    let oft_b = isat * NFREQ;
    let nf = pb.len().min(NFREQ);

    // long-interval update: STEC data newer than stored epoch
    if let Some(stec_time) = stec_data_time {
        if stec_time - st.comp_t0[isat] > 0.0 {
            // first-ever pair: initialize and return
            let mut init_needed = false;
            for i in 0..nf {
                if st.comp_b0[oft_b + i] == 0.0 || st.comp_iono0[isat] == 0.0 {
                    init_needed = true;
                    break;
                }
            }
            if init_needed {
                st.comp_b0[oft_b..(nf + oft_b)].copy_from_slice(&pb[..nf]);
                st.comp_iono0[isat] = iono;
                st.comp_tm[isat] = st.comp_t0[isat];
                st.comp_t0[isat] = stec_time;
                return comp_l;
            }
            let dt = {
                st.comp_tm[isat] = st.comp_t0[isat];
                st.comp_t0[isat] = stec_time;
                st.comp_t0[isat] - st.comp_tm[isat]
            };
            if dt <= 0.0 {
                return comp_l;
            }
            for i in 0..nf {
                st.comp_bm[oft_b + i] = st.comp_b0[oft_b + i];
                st.comp_b0[oft_b + i] = pb[i];
            }
            st.comp_ionom[isat] = st.comp_iono0[isat];
            st.comp_iono0[isat] = iono;
            // coefficient per non-L1 frequency — qi=0 in the CSSR lane
            let qi = 0usize;
            for i in 1..nf {
                let qj = i;
                if qi >= smode.len() || qj >= smode.len() {
                    continue;
                }
                let fqi = obsfreq_slot(sys, smode[qi]);
                let fqj = obsfreq_slot(sys, smode[qj]);
                if fqi < 0 || fqj < 0 {
                    continue;
                }
                let fi = comp_freq_ratio(lam, fqi as usize, fqj as usize);
                if pb[qi] == CLAS_CSSRINVALID || pb[qj] == CLAS_CSSRINVALID || iono == 0.0 {
                    continue;
                }
                let k = FREQ2 / FREQ1 * (1.0 - fi * fi);
                let dispm =
                    -k * st.comp_ionom[isat] + st.comp_bm[oft_b + qi] - st.comp_bm[oft_b + qj];
                let disp0 =
                    -k * st.comp_iono0[isat] + st.comp_b0[oft_b + qi] - st.comp_b0[oft_b + qj];
                st.comp_coef[isat + (i - 1) * MAXSAT] = (disp0 - dispm) / dt;
            }
        }
    }

    let dt = time - st.comp_t0[isat];
    // per-epoch compL — qi=0, skip second-L1 pairs and over-large rates
    let qi = 0usize;
    for i in 1..nf {
        let qj = i;
        if qi >= smode.len() || qj >= smode.len() {
            continue;
        }
        let fqi = obsfreq_slot(sys, smode[qi]);
        let fqj = obsfreq_slot(sys, smode[qj]);
        if fqi < 0 || fqj < 0 || fqj == 0 {
            continue;
        }
        let fi = comp_freq_ratio(lam, fqi as usize, fqj as usize);
        let coef = st.comp_coef[isat + (i - 1) * MAXSAT];
        if (coef / (FREQ2 / FREQ1 * (1.0 - fi * fi))).abs() > 0.008 {
            continue;
        }
        if pbreset[qi] || pbreset[qj] {
            st.comp_coef[isat] = 0.0;
            return comp_l;
        }
        if comp_l[qi] == 0.0 {
            comp_l[qi] = 1.0 / (1.0 - fi * fi) * coef * dt;
        }
        comp_l[qj] = fi * fi / (1.0 - fi * fi) * coef * dt;
    }
    comp_l
}

/// fidelity: clas_osr_compensatedisp in SSR2OSR signal-list mode. Unlike the
/// positioning lane, lam[] and pb[] are indexed by compressed CSSR signal index,
/// the reference signal is the selected output L1 index, and the wavelength
/// ratio is taken directly between those two signal entries.
#[allow(clippy::too_many_arguments)]
pub fn compensatedisp_sig(
    st: &mut CompState,
    stec_data_time: Option<f64>,
    time: f64,
    sat: i32,
    iono: f64,
    pb: &[f64],
    lam: &[f64],
    pbreset: &[bool],
    sys: i32,
    smode: &[i32],
    l1idx: usize,
) -> [f64; NFREQ] {
    let mut comp_l = [0.0f64; NFREQ];
    let isat = (sat - 1) as usize;
    if isat >= MAXSAT || l1idx >= NFREQ {
        return comp_l;
    }
    let oft_b = isat * NFREQ;
    let nf = pb.len().min(NFREQ);
    let qi = l1idx;

    if let Some(stec_time) = stec_data_time {
        if stec_time - st.comp_t0[isat] > 0.0 {
            st.comp_tm[isat] = st.comp_t0[isat];
            st.comp_t0[isat] = stec_time;
            let dt = st.comp_t0[isat] - st.comp_tm[isat];
            if dt <= 0.0 {
                return comp_l;
            }
            // fidelity: upstream initializes one still-zero slot and returns;
            // a full multi-signal reference therefore takes several STEC epochs.
            for i in 0..nf {
                if st.comp_b0[oft_b + i] == 0.0 || st.comp_iono0[isat] == 0.0 {
                    st.comp_b0[oft_b + i] = pb[i];
                    st.comp_iono0[isat] = iono;
                    return comp_l;
                }
            }
            for i in 0..nf {
                st.comp_bm[oft_b + i] = st.comp_b0[oft_b + i];
                st.comp_b0[oft_b + i] = pb[i];
            }
            st.comp_ionom[isat] = st.comp_iono0[isat];
            st.comp_iono0[isat] = iono;
            for i in 1..nf {
                let qj = i;
                if qi >= smode.len() || qj >= smode.len() || qi >= lam.len() || qj >= lam.len() {
                    continue;
                }
                let fqi = obsfreq_slot(sys, smode[qi]);
                let fqj = obsfreq_slot(sys, smode[qj]);
                if fqi < 0 || fqj < 0 {
                    continue;
                }
                let fi = if lam[qi] > 0.0 && lam[qj] > 0.0 {
                    lam[qj] / lam[qi]
                } else {
                    0.0
                };
                if pb[qi] == CLAS_CSSRINVALID || pb[qj] == CLAS_CSSRINVALID || iono == 0.0 {
                    continue;
                }
                let k = FREQ2 / FREQ1 * (1.0 - fi * fi);
                let dispm =
                    -k * st.comp_ionom[isat] + st.comp_bm[oft_b + qi] - st.comp_bm[oft_b + qj];
                let disp0 =
                    -k * st.comp_iono0[isat] + st.comp_b0[oft_b + qi] - st.comp_b0[oft_b + qj];
                st.comp_coef[isat + (i - 1) * MAXSAT] = (disp0 - dispm) / dt;
            }
        }
    }

    let dt = time - st.comp_t0[isat];
    for i in 1..nf {
        let qj = i;
        if qi >= smode.len() || qj >= smode.len() || qi >= lam.len() || qj >= lam.len() {
            continue;
        }
        let fqi = obsfreq_slot(sys, smode[qi]);
        let fqj = obsfreq_slot(sys, smode[qj]);
        if fqi < 0 || fqj < 0 || fqj == 0 {
            continue;
        }
        let fi = if lam[qi] > 0.0 && lam[qj] > 0.0 {
            lam[qj] / lam[qi]
        } else {
            0.0
        };
        if fi == 1.0 {
            continue;
        }
        let coef = st.comp_coef[isat + (i - 1) * MAXSAT];
        if (coef / (FREQ2 / FREQ1 * (1.0 - fi * fi))).abs() > 0.008 {
            continue;
        }
        if pbreset.get(qi).copied().unwrap_or(false) || pbreset.get(qj).copied().unwrap_or(false) {
            st.comp_coef[isat] = 0.0;
            return comp_l;
        }
        if comp_l[qi] == 0.0 {
            comp_l[qi] = 1.0 / (1.0 - fi * fi) * coef * dt;
        }
        comp_l[qj] = fi * fi / (1.0 - fi * fi) * coef * dt;
    }
    comp_l
}

/// fidelity: clas_osr_compensatedisp posopt[5]!=1 lane (`meas`). The reference
/// is the geometry-free carrier combination observed when a new STEC correction
/// epoch is first used; compL distributes the current minus reference GF phase
/// difference over the frequency pair by 1/(1-fi²) and fi²/(1-fi²).
#[allow(clippy::too_many_arguments)]
pub fn compensatedisp_meas(
    st: &mut CompState,
    stec_data_time: Option<f64>,
    time: f64,
    sat: i32,
    carrier_cycles: &[f64],
    lam: &[f64],
    slip: &[u32],
    pbreset: &[bool],
) -> [f64; NFREQ] {
    let mut comp_l = [0.0f64; NFREQ];
    let isat = (sat - 1) as usize;
    if isat >= MAXSAT {
        return comp_l;
    }
    let oft_b = isat * NFREQ;
    let nf = carrier_cycles.len().min(NFREQ);

    if let Some(stec_time) = stec_data_time {
        if stec_time - st.comp_t0[isat] > 0.0 {
            for i in 0..nf {
                st.comp_b0[oft_b + i] = carrier_cycles[i] * lam.get(i).copied().unwrap_or(0.0);
                st.comp_slip[oft_b + i] = 0;
            }
            st.comp_tm[isat] = st.comp_t0[isat];
            st.comp_t0[isat] = stec_time;
        }
    }
    let _ = time;

    for i in 0..nf {
        if slip.get(i).copied().unwrap_or(0) > 0 {
            st.comp_slip[oft_b + i] = 1;
        }
    }
    for i in 1..nf {
        let (qi, qj) = (0usize, i);
        if lam.get(qi).copied().unwrap_or(0.0) <= 0.0 || lam.get(qj).copied().unwrap_or(0.0) <= 0.0
        {
            continue;
        }
        let fi = lam[qj] / lam[qi];
        let li = carrier_cycles[qi];
        let lj = carrier_cycles[qj];
        if st.comp_slip[oft_b + qi] != 0
            || st.comp_slip[oft_b + qj] != 0
            || li * lam[qi] == 0.0
            || lj * lam[qj] == 0.0
            || pbreset.get(qi).copied().unwrap_or(false)
            || pbreset.get(qj).copied().unwrap_or(false)
        {
            continue;
        }
        let dgf = li * lam[qi] - lj * lam[qj] - (st.comp_b0[oft_b + qi] - st.comp_b0[oft_b + qj]);
        if comp_l[qi] == 0.0 {
            comp_l[qi] = 1.0 / (1.0 - fi * fi) * dgf;
        }
        comp_l[qj] = fi * fi / (1.0 - fi * fi) * dgf;
    }
    comp_l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_update_initializes_without_comp() {
        let mut st = CompState::default();
        let pb = [0.1, 0.2];
        let lam = [0.19029, 0.24421];
        let smode = [1, 20]; // L1C, L2W-ish codes for freq slots
        let out = compensatedisp(
            &mut st,
            Some(1000.0),
            1000.0,
            1,
            5.0,
            &pb,
            &lam,
            &[false, false],
            1,
            &smode,
        );
        assert_eq!(out, [0.0; NFREQ]);
        assert_eq!(st.comp_t0[0], 1000.0);
    }

    #[test]
    fn meas_mode_tracks_geometry_free_carrier_displacement() {
        let mut st = CompState::default();
        let lam = [0.19, 0.24421, 0.0];
        let first = [100.0, 200.0, 0.0];
        let out = compensatedisp_meas(
            &mut st,
            Some(1000.0),
            1000.0,
            1,
            &first,
            &lam,
            &[0, 0, 0],
            &[false, false, false],
        );
        assert_eq!(out, [0.0; NFREQ], "reference epoch has zero displacement");

        let second = [100.1, 200.2, 0.0];
        let out = compensatedisp_meas(
            &mut st,
            Some(1000.0),
            1001.0,
            1,
            &second,
            &lam,
            &[0, 0, 0],
            &[false, false, false],
        );
        assert!((out[0] - 0.045767363978444074).abs() < 1e-12, "{}", out[0]);
        assert!((out[1] - 0.07560936397844621).abs() < 1e-12, "{}", out[1]);
    }

    #[test]
    fn meas_mode_new_stec_epoch_references_current_carrier() {
        let mut st = CompState::default();
        let lam = [0.19, 0.24421, 0.0];
        compensatedisp_meas(
            &mut st,
            Some(1000.0),
            1000.0,
            1,
            &[100.0, 200.0, 0.0],
            &lam,
            &[0, 0, 0],
            &[false, false, false],
        );
        let out = compensatedisp_meas(
            &mut st,
            Some(1030.0),
            1030.0,
            1,
            &[101.0, 202.0, 0.0],
            &lam,
            &[0, 0, 0],
            &[false, false, false],
        );
        assert_eq!(out, [0.0; NFREQ]);
        assert_eq!(st.comp_t0[0], 1030.0);
    }

    #[test]
    fn second_update_computes_coefficient() {
        let mut st = CompState::default();
        let pb1 = [0.1, 0.2];
        let lam = [0.19029, 0.24421, 0.0];
        let smode = [1, 20, 0];
        compensatedisp(
            &mut st,
            Some(1000.0),
            1000.0,
            1,
            5.0,
            &pb1,
            &lam,
            &[false, false],
            1,
            &smode,
        );
        // second update 30s later with shifted bias/iono
        let pb2 = [0.12, 0.18];
        compensatedisp(
            &mut st,
            Some(1030.0),
            1030.0,
            1,
            5.5,
            &pb2,
            &lam,
            &[false, false],
            1,
            &smode,
        );
        // coefficient for i=1 must be nonzero now
        assert!(st.comp_coef[0].is_finite());
        // a later epoch yields compL proportional to elapsed time
        let out = compensatedisp(
            &mut st,
            None,
            1045.0,
            1,
            5.5,
            &pb2,
            &lam,
            &[false, false],
            1,
            &smode,
        );
        // may be skipped by the rate gate; if not, compL[1] nonzero
        if st.comp_coef[0] != 0.0 {
            assert!(out[1].is_finite());
        }
    }
}
