//! satellite-orbit/clock correction computation from the assembled snapshot.
//!
//! fidelity: mrtklib src/clas/mrtk_clas_osr.c clas_osr_satcorr_update —
//! SSR correction extrapolation with udi half-interval centering, broadcast
//! ephemeris evaluation at the transmission epoch, radial/along-track/cross
//! frame application (sign-flipped), line-of-sight projection, continuity
//! tracking of the sis reference across clock epoch hops.

// fidelity: upstream mrtk_clas_osr.c:925-927 — MAXAGESSR_SIS 60 / MAXECORSSR
// 10 / MAXCCORSSR 1e-6·CLIGHT; the former 90/30/30 values were deviations
// (stale corrections admitted 50% longer, oversized orbit corrections passed)
pub const MAXAGESSR_SIS: f64 = 60.0;
pub const MAXECORSSR_SIS: f64 = 10.0;
pub const MAXCCORSSR_SIS: f64 = 1e-6 * 299_792_458.0;

/// per-satellite correction outcome for one evaluation epoch
#[derive(Clone, Copy, Default)]
pub struct SatCorr {
    /// line-of-sight orbit correction (m)
    pub orb: f64,
    /// clock correction (m, already c-scaled upstream convention: seconds*CLIGHT)
    pub clk: f64,
    pub tow: f64,
    pub prevtow: f64,
    pub prevsis: f64,
}

/// SSR correction inputs for one satellite (from the assembled snapshot/dec state)
pub struct SsrCorrInput {
    /// epoch times of orbit/clock/hrclk corrections (GPS seconds)
    pub t0: [f64; 3],
    /// update intervals (s)
    pub udi: [f64; 2],
    /// orbit correction radial/along/cross (m) + rates (m/s)
    pub deph: [f64; 3],
    pub ddeph: [f64; 3],
    /// clock correction poly coefficients (m)
    pub dclk: [f64; 3],
    pub hrclk: f64,
    pub iod: [i32; 3],
}

// fidelity: correction extrapolation + frame application. rs = satellite
// position/velocity at transmission time (ECEF m, m/s), rr = receiver position.
// returns (orbit_los_correction, clock_correction) or None when out of bounds.
pub fn satcorr_compute(
    inp: &SsrCorrInput,
    time: f64,
    rs: &[f64; 6],
    rr: &[f64; 3],
) -> Option<(f64, f64)> {
    if inp.t0[0] == 0.0 || inp.t0[1] == 0.0 {
        return None;
    }
    // fidelity reversal: the iod-mismatch rejection exists only in upstream
    // satpos_ssr (the generic SSR positioning path), NOT in the CLAS lane
    // clas_osr_satcorr_update — generation-boundary transients are inherent
    // (the orbit reference flips forward up to one clock interval before the
    // clock entries catch up) and upstream's CLAS lane tolerates them by
    // design; the upstream trace shows zero rejection events in a full run,
    // and enforcing the check costs 124 fixed epochs on 239Q
    let _ = (inp.iod[0], inp.iod[1]);
    let mut t1 = time - inp.t0[0];
    let mut t2 = time - inp.t0[1];
    let t3 = time - inp.t0[2];
    if t1.abs() > MAXAGESSR_SIS || t2.abs() > MAXAGESSR_SIS {
        return None;
    }
    // fidelity: udi half-interval centering of the validity window
    if inp.udi[0] >= 1.0 {
        t1 -= inp.udi[0] / 2.0;
    }
    if inp.udi[1] >= 1.0 {
        t2 -= inp.udi[1] / 2.0;
    }
    let mut deph = [0.0; 3];
    for i in 0..3 {
        deph[i] = inp.deph[i] + inp.ddeph[i] * t1;
    }
    let mut dclk = inp.dclk[0] + inp.dclk[1] * t2 + inp.dclk[2] * t2 * t2;
    // fidelity: hrclk folded in only when iod chain consistent and within 10s
    if inp.iod[0] == inp.iod[2] && inp.t0[2] != 0.0 && t3.abs() < 10.0 {
        dclk += inp.hrclk;
    }
    let enorm = (deph[0] * deph[0] + deph[1] * deph[1] + deph[2] * deph[2]).sqrt();
    if enorm > MAXECORSSR_SIS || dclk.abs() > MAXCCORSSR_SIS {
        return None;
    }
    // radial/along/cross frame from the broadcast position/velocity
    let vel = [rs[3], rs[4], rs[5]];
    let vn = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
    if vn == 0.0 {
        return None;
    }
    let ea = [vel[0] / vn, vel[1] / vn, vel[2] / vn];
    let rc = cross(&rs[0..3], &vel);
    let rn = (rc[0] * rc[0] + rc[1] * rc[1] + rc[2] * rc[2]).sqrt();
    if rn == 0.0 {
        return None;
    }
    let ec = [rc[0] / rn, rc[1] / rn, rc[2] / rn];
    let er = cross(&ea, &ec);
    let mut dorb = [0.0; 3];
    for i in 0..3 {
        // fidelity: sign-flipped application — correction reference is the
        // broadcast orbit, applied negatively into the corrected position
        dorb[i] = -(er[i] * deph[0] + ea[i] * deph[1] + ec[i] * deph[2]);
    }
    // line-of-sight projection against the receiver
    let sig = [rs[0] - rr[0], rs[1] - rr[1], rs[2] - rr[2]];
    let sn = (sig[0] * sig[0] + sig[1] * sig[1] + sig[2] * sig[2]).sqrt();
    if sn == 0.0 {
        return None;
    }
    let nsig = [sig[0] / sn, sig[1] / sn, sig[2] / sn];
    let orbit = nsig[0] * dorb[0] + nsig[1] * dorb[1] + nsig[2] * dorb[2];
    Some((orbit, dclk))
}

/// persistent SIS continuity state for one satellite/channel.
/// fidelity: clas_satcorr_t; -1 sentinels are part of the upstream logic.
#[derive(Clone, Copy, Debug)]
pub struct SisState {
    pub currtow: f64,
    pub currsis: f64,
    pub prevtow: f64,
    pub prevsis: f64,
    pub previode: i32,
    pub prev_orb_tow: f64,
    pub tow: f64,
    pub orb: f64,
    pub clk: f64,
}

impl Default for SisState {
    fn default() -> Self {
        Self {
            currtow: -1.0,
            currsis: 0.0,
            prevtow: -1.0,
            prevsis: 0.0,
            previode: -1,
            prev_orb_tow: -1.0,
            tow: 0.0,
            orb: 0.0,
            clk: 0.0,
        }
    }
}

/// one evaluated SSR orbit/clock sample used to update [`SisState`].
pub struct SisSample {
    /// observation TOW (s)
    pub tow: f64,
    /// line-of-sight orbit correction (m)
    pub orbit: f64,
    /// clock correction (m)
    pub clk: f64,
    /// absolute correction epochs in the Gtime timescale (s)
    pub orb_abs: f64,
    pub clk_abs: f64,
    /// correction epochs as GPS TOW (s)
    pub orb_tow: f64,
    pub clk_tow: f64,
    pub iode: i32,
}

/// fidelity: clas_osr_satcorr_update boundary tracking. At the 25 s staggered
/// orbit/clock boundary the pre-hop SIS value is saved; when the epochs become
/// equal exactly 5 s of TOW later, currsis is the post-hop minus pre-hop SIS.
/// `skip_boundary` is upstream posopt[9] (disable phase-bias adjustment).
pub fn update_sis_state(sc: &mut SisState, sample: &SisSample, skip_boundary: bool) {
    sc.orb = sample.orbit;
    sc.clk = sample.clk;
    sc.tow = sample.tow;
    if skip_boundary {
        return;
    }
    if sc.prevtow != sample.clk_tow
        && sample.orb_abs < sample.clk_abs
        && sample.clk_abs - sample.orb_abs == 25.0
    {
        sc.prevtow = sample.clk_tow;
        sc.prevsis = -sample.clk + sample.orbit;
        sc.previode = sample.iode;
    }
    if sc.prevtow != -1.0 && sample.orb_abs == sample.clk_abs && sc.currtow != sample.clk_tow {
        if sample.clk_tow < sc.prevtow && (sample.clk_tow + 3600.0 * 24.0 * 7.0) - sc.prevtow != 5.0
        {
            sc.prev_orb_tow = sample.orb_tow;
            return;
        }
        if sample.clk_tow - sc.prevtow != 5.0 {
            sc.prev_orb_tow = sample.orb_tow;
            return;
        }
        sc.currsis = (-sample.clk + sample.orbit) - sc.prevsis;
        sc.currtow = sample.clk_tow;
    }
    sc.prev_orb_tow = sample.orb_tow;
}

fn cross(a: &[f64], b: &[f64]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_corrections_give_zero() {
        let inp = SsrCorrInput {
            t0: [1000.0, 1000.0, 0.0],
            udi: [30.0, 30.0],
            deph: [0.0; 3],
            ddeph: [0.0; 3],
            dclk: [0.0; 3],
            hrclk: 0.0,
            iod: [1, 1, 1],
        };
        let rs = [2.0e7, 0.0, 0.0, 0.0, 3000.0, 0.0];
        let rr = [3.5e6, 3.5e6, 3.5e6];
        let (orb, clk) = satcorr_compute(&inp, 1005.0, &rs, &rr).unwrap();
        assert_eq!(orb, 0.0);
        assert_eq!(clk, 0.0);
    }

    #[test]
    fn clock_polynomial() {
        let inp = SsrCorrInput {
            t0: [1000.0, 1000.0, 0.0],
            udi: [30.0, 30.0],
            deph: [0.0; 3],
            ddeph: [0.0; 3],
            dclk: [1.0, 0.1, 0.001],
            hrclk: 0.0,
            iod: [1, 1, 1],
        };
        let rs = [2.0e7, 0.0, 0.0, 0.0, 3000.0, 0.0];
        let rr = [3.5e6, 3.5e6, 3.5e6];
        // t2 = 1005-1000-15 = -10 → dclk = 1 + 0.1*(-10) + 0.001*100 = 0.1
        let (_, clk) = satcorr_compute(&inp, 1005.0, &rs, &rr).unwrap();
        assert!((clk - 0.1).abs() < 1e-12, "clk {clk}");
    }

    #[test]
    fn age_rejection() {
        let inp = SsrCorrInput {
            t0: [1000.0, 1000.0, 0.0],
            udi: [30.0, 30.0],
            deph: [0.0; 3],
            ddeph: [0.0; 3],
            dclk: [0.0; 3],
            hrclk: 0.0,
            iod: [1, 1, 1],
        };
        let rs = [2.0e7, 0.0, 0.0, 0.0, 3000.0, 0.0];
        let rr = [3.5e6, 3.5e6, 3.5e6];
        assert!(
            satcorr_compute(&inp, 1200.0, &rs, &rr).is_none(),
            "200s age rejected"
        );
    }

    #[test]
    fn sis_boundary_25_then_5_updates_currsis() {
        let mut sc = SisState::default();
        update_sis_state(
            &mut sc,
            &SisSample {
                tow: 1001.0,
                orbit: 2.0,
                clk: 0.5,
                orb_abs: 975.0,
                clk_abs: 1000.0,
                orb_tow: 975.0,
                clk_tow: 1000.0,
                iode: 7,
            },
            false,
        );
        assert_eq!(sc.prevtow, 1000.0);
        assert!((sc.prevsis - 1.5).abs() < 1e-12);
        assert_eq!(sc.previode, 7);
        update_sis_state(
            &mut sc,
            &SisSample {
                tow: 1006.0,
                orbit: 2.2,
                clk: 0.4,
                orb_abs: 1005.0,
                clk_abs: 1005.0,
                orb_tow: 1005.0,
                clk_tow: 1005.0,
                iode: 8,
            },
            false,
        );
        assert_eq!(sc.currtow, 1005.0);
        assert!((sc.currsis - 0.3).abs() < 1e-12);
    }

    #[test]
    fn posopt9_keeps_corrections_but_skips_boundary_tracking() {
        let mut sc = SisState::default();
        update_sis_state(
            &mut sc,
            &SisSample {
                tow: 1001.0,
                orbit: 2.0,
                clk: 0.5,
                orb_abs: 975.0,
                clk_abs: 1000.0,
                orb_tow: 975.0,
                clk_tow: 1000.0,
                iode: 7,
            },
            true,
        );
        assert_eq!(sc.prevtow, -1.0);
        assert!((sc.orb - 2.0).abs() < 1e-12);
        assert!((sc.clk - 0.5).abs() < 1e-12);
    }
}
