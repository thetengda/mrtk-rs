//! corrected-measurement formation (zenith-delay residual lane).
//!
//! fidelity: mrtklib src/clas/mrtk_clas_osr.c clas_osr_zdres core formulas —
//! per-frequency correction assembly:
//!   PRC = trop + relatv + antr + fi²·(F2/F1)·iono + cbias        (code)
//!   CPC = trop + relatv + antr − fi²·(F2/F1)·iono + pbias + wup + comp  (phase)
//! with the ionosphere sign flip between code and phase and the F2/F1
//! frequency scaling. model = geometric range − c·dts + correction.

pub const CLIGHT: f64 = 299_792_458.0;
pub const FREQ1: f64 = 1.57542e9;
pub const FREQ2: f64 = 1.22760e9;

/// per-frequency corrected measurement pair
#[derive(Clone, Copy, Default)]
pub struct CorrMeas {
    /// code correction (m) — additive into the geometric model
    pub prc: f64,
    /// phase correction (m)
    pub cpc: f64,
}

// fidelity: the core PRC/CPC assembly. inputs are the per-epoch correction
// terms from corrmeas + windup + antenna + displacement compensation.
#[allow(clippy::too_many_arguments)]
pub fn assemble_corrections(
    trop: f64,
    relatv: f64,
    antr: f64,
    iono_l1_m: f64,
    fi: f64,
    cbias: f64,
    pbias: f64,
    wup_l: f64,
    comp_l: f64,
) -> CorrMeas {
    let iono_term = fi * fi * FREQ2 / FREQ1 * iono_l1_m;
    CorrMeas {
        prc: trop + relatv + antr + iono_term + cbias,
        cpc: trop + relatv + antr - iono_term + pbias + wup_l + comp_l,
    }
}

// fidelity: model formation — geometric range minus satellite clock plus the
// correction; phase and code rows. r = geodist, dts = satellite clock (s)
pub fn model_rows(r: f64, dts: f64, corr: &CorrMeas) -> (f64, f64) {
    let base = r - CLIGHT * dts;
    (base + corr.cpc, base + corr.prc)
}

/// phase windup in cycles for CLAS corrected measurements. fidelity: the
/// local windupcorr in mrtk_clas_osr.c, not the yaw-attitude model used by
/// conventional PPP: satellite yaw is approximated from orbital velocity plus
/// Earth rotation, and the receiver basis is east/north from xyz2enu. The two
/// models differ by several centimetres of carrier range on QZSS and decide
/// narrow PAR validations.
pub fn phase_windup_clas(rs6: &[f64; 6], rr: &[f64; 3], phw: &mut f64) -> f64 {
    fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    fn normv(a: [f64; 3]) -> Option<[f64; 3]> {
        let n = dot(a, a).sqrt();
        (n > 0.0).then(|| [a[0] / n, a[1] / n, a[2] / n])
    }
    let Some(ek) = normv([rr[0] - rs6[0], rr[1] - rs6[1], rr[2] - rs6[2]]) else {
        return *phw;
    };
    let Some(ezs) = normv([-rs6[0], -rs6[1], -rs6[2]]) else {
        return *phw;
    };
    const OMGE: f64 = 7.2921151467e-5;
    let omega_cross_r = [-OMGE * rs6[1], OMGE * rs6[0], 0.0];
    let Some(ess) = normv([
        rs6[3] + omega_cross_r[0],
        rs6[4] + omega_cross_r[1],
        rs6[5] + omega_cross_r[2],
    ]) else {
        return *phw;
    };
    let Some(eys) = normv(cross(ezs, ess)) else {
        return *phw;
    };
    let exs = cross(eys, ezs);

    let pos = mrtk_core::coord::ecef2pos(rr);
    let (sinlat, coslat) = (pos[0].sin(), pos[0].cos());
    let (sinlon, coslon) = (pos[1].sin(), pos[1].cos());
    let exr = [-sinlon, coslon, 0.0];
    let eyr = [-sinlat * coslon, -sinlat * sinlon, coslat];
    let eks = cross(ek, eys);
    let ekr = cross(ek, eyr);
    let mut ds = [0.0; 3];
    let mut dr = [0.0; 3];
    for i in 0..3 {
        ds[i] = exs[i] - ek[i] * dot(ek, exs) - eks[i];
        dr[i] = exr[i] - ek[i] * dot(ek, exr) + ekr[i];
    }
    let nds = dot(ds, ds).sqrt();
    let ndr = dot(dr, dr).sqrt();
    if nds == 0.0 || ndr == 0.0 {
        return *phw;
    }
    let cosp = (dot(ds, dr) / nds / ndr).clamp(-1.0, 1.0);
    let mut ph = cosp.acos() / (2.0 * std::f64::consts::PI);
    if dot(ek, cross(ds, dr)) < 0.0 {
        ph = -ph;
    }
    *phw = ph + (*phw - ph + 0.5).floor();
    *phw
}

// fidelity: shapiro relativistic correction — posopt[7] gated upstream
pub fn shapiro(rs: &[f64; 6], rr: &[f64; 3]) -> f64 {
    let r1 = (rs[0] * rs[0] + rs[1] * rs[1] + rs[2] * rs[2]).sqrt();
    let r2 = (rr[0] * rr[0] + rr[1] * rr[1] + rr[2] * rr[2]).sqrt();
    let d = ((rs[0] - rr[0]).powi(2) + (rs[1] - rr[1]).powi(2) + (rs[2] - rr[2]).powi(2)).sqrt();
    const MU: f64 = 3.986005e14;
    2.0 * MU / CLIGHT / CLIGHT * ((r1 + r2 + d) / (r1 + r2 - d)).ln()
}

// fidelity: clas_osr_prectrop — EXACT upstream: dry and wet parts scaled by
// the user-location vertical delays and summed through their own mappings:
//   trop = m_d·tdvd·ztd_ratio + m_w·twvd·zwd_ratio
pub fn prectrop_apply(
    ztd_ratio: f64,
    zwd_ratio: f64,
    tdv_user: f64,
    twv_user: f64,
    m_d: f64,
    m_w: f64,
) -> f64 {
    m_d * tdv_user * ztd_ratio + m_w * twv_user * zwd_ratio
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iono_sign_flip() {
        let c = assemble_corrections(0.1, 0.0, 0.0, 1.0, 1.0, 0.5, 0.2, 0.0, 0.0);
        let iono = FREQ2 / FREQ1;
        assert!((c.prc - (0.1 + iono + 0.5)).abs() < 1e-12, "code +iono");
        assert!((c.cpc - (0.1 - iono + 0.2)).abs() < 1e-12, "phase -iono");
    }

    #[test]
    fn model_formation() {
        let corr = CorrMeas { prc: 1.0, cpc: 2.0 };
        let (phase, code) = model_rows(2.0e7, 1e-5, &corr);
        let base = 2.0e7 - CLIGHT * 1e-5;
        assert!((phase - (base + 2.0)).abs() < 1e-6);
        assert!((code - (base + 1.0)).abs() < 1e-6);
    }

    #[test]
    fn shapiro_magnitude() {
        // gps satellite at 20200km, receiver at surface — expect ~1-2cm
        let rs = [2.0e7, 1.0e7, 1.5e7, 0.0, 3000.0, 0.0];
        let rr = [3.5e6, 3.5e6, 3.5e6];
        let s = shapiro(&rs, &rr);
        assert!(s.abs() < 0.05 && s.abs() > 0.001, "shapiro {s}");
    }
}

// ---------------------------------------------------------------------------
// fidelity: clas_osr_adjust_cpc/prc — clock-correction epoch-hop consistency.
// When the tracked SIS epoch is exactly 30 s later than the pbias reference
// epoch, the SIS discontinuity compensation is subtracted once. The returned
// flag is upstream's IODE-change flag used by adjust_r_dts.
pub fn adjust_epoch_hop_flag(
    corr_val: f64,
    pbias_tow: f64,
    currtow: f64,
    currsis: f64,
    iode: i32,
    previode: i32,
) -> (f64, f64, bool) {
    if pbias_tow == currtow {
        return (corr_val, 0.0, false);
    }
    if currtow < pbias_tow && (currtow + 3600.0 * 24.0 * 7.0) - pbias_tow != 30.0 {
        return (corr_val, 0.0, false);
    }
    if currtow - pbias_tow != 30.0 {
        return (corr_val, 0.0, false);
    }
    (corr_val - currsis, currsis, iode != previode)
}

pub fn adjust_epoch_hop(corr_val: f64, pbias_tow: f64, currtow: f64, sis: f64) -> f64 {
    adjust_epoch_hop_flag(corr_val, pbias_tow, currtow, sis, 0, 0).0
}

#[cfg(test)]
mod hop_tests {
    #[test]
    fn exact_30s_hop_adjusts() {
        // tracked epoch 30s ahead of the pbias epoch — hop happened
        let out = super::adjust_epoch_hop(10.0, 1000.0, 1030.0, 0.5);
        assert!((out - 9.5).abs() < 1e-12);
    }

    #[test]
    fn iode_change_sets_adjust_r_dts_flag() {
        let (_, sis, flag) = super::adjust_epoch_hop_flag(10.0, 1000.0, 1030.0, 0.5, 8, 7);
        assert!((sis - 0.5).abs() < 1e-12);
        assert!(flag);
        let (_, _, flag) = super::adjust_epoch_hop_flag(10.0, 1000.0, 1030.0, 0.5, 7, 7);
        assert!(!flag);
    }

    #[test]
    fn no_hop_untouched() {
        assert_eq!(super::adjust_epoch_hop(10.0, 1000.0, 1000.0, 0.5), 10.0);
        assert_eq!(
            super::adjust_epoch_hop(10.0, 1000.0, 1015.0, 0.5),
            10.0,
            "non-30s offset untouched"
        );
    }

    #[test]
    fn upstream_week_wrap_branch_is_unreachable_and_replicated() {
        // upstream first accepts the week-wrapped 30 s case, but then applies
        // the non-wrapped currtow-pbias==30 check, so no wrapped case reaches
        // the subtraction. keep that exact control flow rather than repairing
        // it silently.
        assert_eq!(super::adjust_epoch_hop(10.0, 604790.0, 10.0, 0.5), 10.0);
    }
}

// ---------------------------------------------------------------------------
// fidelity: clas_osr_healthexclude — non-QZS unhealthy satellites dropped
// wholesale; QZS applies per-band health bits (L1 0x20 / L2 0x08 / L5 0x04)
// masking only the affected signals
pub enum Health {
    Ok,
    Exclude,
    MaskBands(u32),
}

pub fn healthexclude(is_qzss: bool, svh: i32) -> Health {
    if svh == 0 {
        return Health::Ok;
    }
    if !is_qzss {
        return Health::Exclude;
    }
    if svh & 0x2C == 0 {
        return Health::Ok;
    }
    let mut mask = 0u32;
    if svh & 0x20 != 0 {
        mask |= 1; // L1 affected
    }
    if svh & 0x08 != 0 {
        mask |= 2; // L2
    }
    if svh & 0x04 != 0 {
        mask |= 5; // L5 — bit position carries the band number upstream-style
    }
    Health::MaskBands(mask)
}

#[cfg(test)]
mod health_tests {
    use super::*;

    #[test]
    fn healthy_passes() {
        assert!(matches!(healthexclude(false, 0), Health::Ok));
    }

    #[test]
    fn gps_unhealthy_excluded() {
        assert!(matches!(healthexclude(false, 0x3F), Health::Exclude));
    }

    #[test]
    fn qzss_band_masked() {
        match healthexclude(true, 0x20) {
            Health::MaskBands(m) => assert!(m & 1 != 0, "L1 bit set"),
            _ => panic!("expected band mask"),
        }
    }
}
