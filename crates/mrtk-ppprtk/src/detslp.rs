//! cycle-slip detection chain.
//!
//! fidelity: mrtk_ppp_rtk.c detslp_ll/detslp_gf + gfmeas_L1L2/gfmeas_L1L5 —
//! LLI-flag driven slips plus geometry-free jump detection on L1-L2 and L1-L5

/// per-observation inputs resolved by the caller
#[derive(Clone)]
pub struct SlipObs {
    pub sat: i32,
    /// phase in cycles per frequency slot (caller-resolved signal plan)
    pub l: Vec<f64>,
    /// loss-of-lock indicator per slot
    pub lli: Vec<u8>,
    /// wavelength per slot in metres
    pub lam: Vec<f64>,
}

// fidelity: gfmeas — geometry-free combination in metres
pub fn gfmeas(l0: f64, l1: f64, lam0: f64, lam1: f64) -> f64 {
    if lam0 == 0.0 || lam1 == 0.0 || l0 == 0.0 || l1 == 0.0 {
        return 0.0;
    }
    lam0 * l0 - lam1 * l1
}

/// slip detection outcome for one epoch: per-satellite slip flags (1-based index-1)
pub struct SlipOut {
    /// slip[sat-1][freq] bitmask
    pub slip: Vec<Vec<u32>>,
    /// gf memory update: [L1-L2, L1-L5]
    pub gf: Vec<[f64; 2]>,
}

// fidelity: detslp_ll + detslp_gf — gf jump threshold thresslip metres
pub fn detslp(
    obs_list: &[SlipObs],
    nf: usize,
    thresslip: f64,
    prev_gf: &[[f64; 2]],
    maxsat: usize,
) -> SlipOut {
    let mut slip = vec![vec![0u32; nf.max(3)]; maxsat];
    let mut gf = prev_gf.to_vec();
    if gf.len() < maxsat {
        gf.resize(maxsat, [0.0; 2]);
    }
    for o in obs_list {
        let si = (o.sat - 1) as usize;
        // fidelity: detslp_ll — LLI bits 1-2 mark receiver-reported slips
        for (j, &lli) in o.lli.iter().enumerate().take(nf) {
            if o.l.get(j).copied().unwrap_or(0.0) != 0.0 && lli & 3 != 0 {
                slip[si][j] = 1;
            }
        }
        if thresslip == 0.0 {
            continue;
        }
        // fidelity: detslp_gf L1-L2
        let g1 = gfmeas(
            o.l.first().copied().unwrap_or(0.0),
            o.l.get(1).copied().unwrap_or(0.0),
            o.lam.first().copied().unwrap_or(0.0),
            o.lam.get(1).copied().unwrap_or(0.0),
        );
        if g1 != 0.0 {
            let g0 = gf[si][0];
            gf[si][0] = g1;
            if g0 != 0.0 && (g1 - g0).abs() > thresslip {
                slip[si][0] |= 1;
                slip[si][1] |= 1;
            }
        }
        // fidelity: detslp_gf L1-L5 — only when 3+ frequencies
        if nf > 2 {
            let g1 = gfmeas(
                o.l.first().copied().unwrap_or(0.0),
                o.l.get(2).copied().unwrap_or(0.0),
                o.lam.first().copied().unwrap_or(0.0),
                o.lam.get(2).copied().unwrap_or(0.0),
            );
            if g1 != 0.0 {
                let g0 = gf[si][1];
                gf[si][1] = g1;
                if g0 != 0.0 && (g1 - g0).abs() > thresslip {
                    slip[si][0] |= 1;
                    slip[si][2] |= 1;
                }
            }
        }
    }
    SlipOut { slip, gf }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lli_flag_sets_slip() {
        let obs = vec![SlipObs {
            sat: 5,
            l: vec![100.0],
            lli: vec![1],
            lam: vec![0.19],
        }];
        let out = detslp(&obs, 2, 0.0, &[], 300);
        assert_eq!(out.slip[4][0], 1);
    }

    #[test]
    fn gf_jump_detected() {
        let obs = vec![SlipObs {
            sat: 5,
            l: vec![100.0, 80.0],
            lli: vec![0, 0],
            lam: vec![0.1903, 0.2442],
        }];
        let mut prev = vec![[0.0; 2]; 300];
        // seed the memory — first pass no detection
        let out1 = detslp(&obs, 2, 0.05, &prev, 300);
        assert_eq!(out1.slip[4][0], 0);
        // jump the phase — second pass detects
        let obs2 = vec![SlipObs {
            sat: 5,
            l: vec![105.0, 80.0],
            lli: vec![0, 0],
            lam: vec![0.1903, 0.2442],
        }];
        prev[4][0] = out1.gf[4][0];
        let out2 = detslp(&obs2, 2, 0.05, &prev, 300);
        assert_eq!(out2.slip[4][0] & 1, 1, "L1 jump propagates to both");
        assert_eq!(out2.slip[4][1] & 1, 1);
    }
}

// ---------------------------------------------------------------------------
// fidelity: update_discnt — phase-discontinuity counter tracking. counters
// live at two shift positions (network/global); a change is flagged when both
// previous and current are valid and the 2-bit counter advanced. the previous
// value updates with the new valid bits present in cur
pub const CLAS_DISC_NET: u32 = 0;
pub const CLAS_DISC_GLB: u32 = 4;
pub const CLAS_DISC_VALID: u8 = 0x04; // bit 2 of each 3-bit field marks validity

pub fn update_discnt(prev: &mut u8, cur: u8) -> bool {
    let shift = [CLAS_DISC_NET, CLAS_DISC_GLB];
    let mut changed = false;
    for &sh in &shift {
        if (cur >> sh) & CLAS_DISC_VALID == 0 {
            continue;
        }
        if (*prev >> sh) & CLAS_DISC_VALID != 0 && ((*prev ^ cur) >> sh) & 3 != 0 {
            changed = true;
        }
        // merge the new valid bits into prev (fidelity: "update the valid bits
        // present in cur into prev")
        let mask = (CLAS_DISC_VALID | 3) << sh;
        *prev = (*prev & !mask) | (cur & mask);
    }
    changed
}

#[cfg(test)]
mod discnt_tests {
    use super::*;

    #[test]
    fn counter_advance_detected() {
        let mut prev = 0x04u8; // valid, counter 0 at net position
        assert!(!update_discnt(&mut prev, 0x04), "same counter no change");
        assert!(update_discnt(&mut prev, 0x05), "counter +1 detected");
    }

    #[test]
    fn invalid_current_no_change() {
        let mut prev = 0x04u8;
        assert!(!update_discnt(&mut prev, 0x00), "invalid cur never flags");
    }

    #[test]
    fn first_valid_no_change() {
        let mut prev = 0x00u8; // no valid history
        assert!(
            !update_discnt(&mut prev, 0x07),
            "first valid sample can't compare"
        );
    }
}
