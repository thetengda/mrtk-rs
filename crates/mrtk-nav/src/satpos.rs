//! Broadcast ephemeris satellite position/clock computation.
//! fidelity: src/data/mrtk_eph.c eph2pos/geph2pos (MRTKLIB develop @ b9bf8206)

use crate::eph::{Eph, Geph, Seph};
use mrtk_core::time::Gtime;

pub const CLIGHT: f64 = 299792458.0;
pub const OMGE: f64 = 7.2921151467e-5;
pub const MU_GPS: f64 = 3.9860050e14;
pub const MU_GAL: f64 = 3.986004418e14;
pub const MU_CMP: f64 = 3.986004418e14;
pub const OMGE_GAL: f64 = 7.2921151467e-5;
pub const OMGE_CMP: f64 = 7.292115e-5;
pub const SIN_5: f64 = -0.0871557427476582;
pub const COS_5: f64 = 0.9961946980917456;
pub const RTOL_KEPLER: f64 = 1e-13;
pub const MAX_ITER_KEPLER: usize = 30;

fn sqr(x: f64) -> f64 {
    x * x
}

#[cfg(target_os = "linux")]
fn upstream_sin_cos(x: f64) -> (f64, f64) {
    #[link(name = "m")]
    unsafe extern "C" {
        fn sincos(x: f64, sin_x: *mut f64, cos_x: *mut f64);
    }
    let mut sin_x = 0.0;
    let mut cos_x = 0.0;
    unsafe { sincos(x, &mut sin_x, &mut cos_x) };
    (sin_x, cos_x)
}

#[cfg(not(target_os = "linux"))]
fn upstream_sin_cos(x: f64) -> (f64, f64) {
    x.sin_cos()
}

/// constellation of a satellite number. fidelity: canonical upstream satsys
/// numbering for the multi-GNSS-enabled b9bf build.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NavSys {
    Gps,
    Glo,
    Gal,
    Qzs,
    Cmp,
    Sbs,
    Irn,
}

pub fn satsys(sat: i32) -> (NavSys, i32) {
    // canonical upstream satno() band layout: GPS 1-32, GLO 33-59, GAL 60-95,
    // QZS 96-105, CMP 106-168, IRN 169-182, SBS 183-221
    match sat {
        1..=32 => (NavSys::Gps, sat),
        33..=59 => (NavSys::Glo, sat - 32),
        60..=95 => (NavSys::Gal, sat - 59),
        96..=105 => (NavSys::Qzs, sat - 95 + 192),
        106..=168 => (NavSys::Cmp, sat - 105),
        169..=182 => (NavSys::Irn, sat - 168),
        _ => (NavSys::Sbs, sat - 182 + 119),
    }
}

/// Satellite position/clock/variance result.
#[derive(Debug, Clone, Copy, Default)]
pub struct SatPos {
    pub rs: [f64; 3],
    pub dts: f64,
    pub var: f64,
}

/// fidelity: var_uraeph (GPS branch; Galileo sisa table ported too)
pub fn var_uraeph(sys: NavSys, ura: i32) -> f64 {
    const URA_VALUE: [f64; 15] = [
        2.4, 3.4, 4.85, 6.85, 9.65, 13.65, 24.0, 48.0, 96.0, 192.0, 384.0, 768.0, 1536.0, 3072.0,
        6144.0,
    ];
    if sys == NavSys::Gal {
        if ura <= 49 {
            return sqr(ura as f64 * 0.01);
        }
        if ura <= 74 {
            return sqr(0.5 + (ura - 50) as f64 * 0.02);
        }
        if ura <= 99 {
            return sqr(1.0 + (ura - 75) as f64 * 0.04);
        }
        if ura <= 125 {
            return sqr(2.0 + (ura - 100) as f64 * 0.16); // fidelity: upstream uses 2.0 (mrtk_eph.c var_uraeph)
        }
        return sqr(500.0); /* STD_GAL_NAPA */
    }
    if !(0..=14).contains(&ura) {
        return sqr(6144.0);
    }
    sqr(URA_VALUE[ura as usize])
}

/// Broadcast ephemeris -> satellite position/clock. fidelity: eph2pos
pub fn satpos_eph(time: Gtime, eph: &Eph) -> SatPos {
    let mut out = SatPos::default();
    if eph.a <= 0.0 {
        return out;
    }
    let tk = time.timediff(&eph.toe);
    let (sys, prn) = satsys(eph.sat);
    let (mu, omge) = match sys {
        NavSys::Gal => (MU_GAL, OMGE_GAL),
        NavSys::Cmp => (MU_CMP, OMGE_CMP),
        _ => (MU_GPS, OMGE),
    };

    let ak = eph.a + eph.adot * tk;
    let m = eph.m0 + ((mu / (eph.a * eph.a * eph.a)).sqrt() + eph.deln + 0.5 * eph.ndot * tk) * tk;

    let mut e = m;
    let mut ek = 0.0;
    let mut n = 0;
    while (e - ek).abs() > RTOL_KEPLER && n < MAX_ITER_KEPLER {
        ek = e;
        let (sin_e_iter, cos_e_iter) = upstream_sin_cos(e);
        e -= (e - eph.e * sin_e_iter - m) / (1.0 - eph.e * cos_e_iter);
        n += 1;
    }
    if n >= MAX_ITER_KEPLER {
        return out; // kepler iteration overflow: zeroed like upstream
    }
    let (sin_e, cos_e) = upstream_sin_cos(e);

    let mut u = ((1.0 - eph.e * eph.e).sqrt() * sin_e).atan2(cos_e - eph.e) + eph.omg;
    let mut r = ak * (1.0 - eph.e * cos_e);
    let mut i = eph.i0 + eph.idot * tk;
    let (sin2u, cos2u) = upstream_sin_cos(2.0 * u);
    u += eph.cus * sin2u + eph.cuc * cos2u;
    r += eph.crs * sin2u + eph.crc * cos2u;
    i += eph.cis * sin2u + eph.cic * cos2u;
    let (sin_u, cos_u) = upstream_sin_cos(u);
    let x = r * cos_u;
    let y = r * sin_u;
    // fidelity: upstream GCC merges paired sin/cos evaluations into glibc
    // sincos calls at -O3; sincos can differ by one ulp from separate calls.
    let (sin_i, cosi) = upstream_sin_cos(i);

    if sys == NavSys::Cmp && (prn <= 5 || prn >= 59) {
        // BeiDou GEO: ref [9] table 4-1
        let o = eph.omg0 + eph.omgd * tk - omge * eph.toes;
        let (sin_o, cos_o) = upstream_sin_cos(o);
        let xg = x * cos_o - y * cosi * sin_o;
        let yg = x * sin_o + y * cosi * cos_o;
        let zg = y * sin_i;
        let (sino, coso) = upstream_sin_cos(omge * tk);
        out.rs[0] = xg * coso + yg * sino * COS_5 + zg * sino * SIN_5;
        out.rs[1] = -xg * sino + yg * coso * COS_5 + zg * coso * SIN_5;
        out.rs[2] = -yg * SIN_5 + zg * COS_5;
    } else {
        let o = eph.omg0 + (eph.omgd - omge) * tk - omge * eph.toes;
        let (sin_o, cos_o) = upstream_sin_cos(o);
        out.rs[0] = x * cos_o - y * cosi * sin_o;
        out.rs[1] = x * sin_o + y * cosi * cos_o;
        out.rs[2] = y * sin_i;
    }

    let tk = time.timediff(&eph.toc);
    out.dts = eph.f0 + eph.f1 * tk + eph.f2 * tk * tk;
    // relativistic correction
    out.dts -= 2.0 * (mu * eph.a).sqrt() * eph.e * sin_e / sqr(CLIGHT);
    out.var = var_uraeph(sys, eph.sva);
    out
}

// fidelity: mrtk_eph.c GLONASS constants (ref [2] GLONASS ICD)
const RE_GLO: f64 = 6378136.0;
const MU_GLO: f64 = 3.9860044e14;
const J2_GLO: f64 = 1.0826257e-3;
const OMGE_GLO: f64 = 7.292115e-5;
const TSTEP: f64 = 60.0;
const ERREPH_GLO: f64 = 5.0;

/// equations of motion for GLONASS numerical integration. fidelity: deq —
/// ref [2] A.3.1.2 with the upstream bug fix for xdot[4], xdot[5]
fn deq(x: &[f64; 6], xdot: &mut [f64; 6], acc: &[f64; 3]) {
    // fidelity: upstream deq uses dot(x,x,3), whose accumulation runs backwards.
    let r2 = x[2] * x[2] + x[1] * x[1] + x[0] * x[0];
    if r2 <= 0.0 {
        for v in xdot.iter_mut() {
            *v = 0.0;
        }
        return;
    }
    let r3 = r2 * r2.sqrt();
    let omg2 = OMGE_GLO * OMGE_GLO;
    let a = 1.5 * J2_GLO * MU_GLO * sqr(RE_GLO) / r2 / r3;
    let b = 5.0 * x[2] * x[2] / r2;
    let c = -MU_GLO / r3 - a * (1.0 - b);
    xdot[0] = x[3];
    xdot[1] = x[4];
    xdot[2] = x[5];
    xdot[3] = (c + omg2) * x[0] + 2.0 * OMGE_GLO * x[4] + acc[0];
    xdot[4] = (c + omg2) * x[1] - 2.0 * OMGE_GLO * x[3] + acc[1];
    xdot[5] = (c - 2.0 * a) * x[2] + acc[2];
}

/// fourth-order Runge-Kutta step. fidelity: glorbit
fn glorbit(t: f64, x: &mut [f64; 6], acc: &[f64; 3]) {
    let mut k1 = [0.0; 6];
    let mut k2 = [0.0; 6];
    let mut k3 = [0.0; 6];
    let mut k4 = [0.0; 6];
    let mut w = [0.0; 6];
    deq(x, &mut k1, acc);
    for i in 0..6 {
        w[i] = x[i] + k1[i] * t / 2.0;
    }
    deq(&w, &mut k2, acc);
    for i in 0..6 {
        w[i] = x[i] + k2[i] * t / 2.0;
    }
    deq(&w, &mut k3, acc);
    for i in 0..6 {
        w[i] = x[i] + k3[i] * t;
    }
    deq(&w, &mut k4, acc);
    for i in 0..6 {
        x[i] += (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]) * t / 6.0;
    }
}

/// GLONASS broadcast ephemeris position/clock by numerical integration.
/// fidelity: geph2pos — fixed-step RK4 in TSTEP=60s steps toward the target time
pub fn geph2pos(time: Gtime, geph: &Geph) -> SatPos {
    let mut t = time.timediff(&geph.toe);
    let dts = -geph.taun + geph.gamn * t;
    let mut x = [0.0; 6];
    x[..3].copy_from_slice(&geph.pos);
    x[3..].copy_from_slice(&geph.vel);
    let mut tt = if t < 0.0 { -TSTEP } else { TSTEP };
    while t.abs() > 1e-9 {
        if t.abs() < TSTEP {
            tt = t;
        }
        glorbit(tt, &mut x, &geph.acc);
        t -= tt;
    }
    SatPos {
        rs: [x[0], x[1], x[2]],
        dts,
        var: sqr(ERREPH_GLO),
    }
}

/// SBAS ephemeris clock bias. fidelity: seph2clk — two iterations of the
/// clock-bias corrected transmit time.
pub fn seph2clk(time: Gtime, seph: &Seph) -> f64 {
    let ts = time.timediff(&seph.t0);
    let mut t = ts;
    for _ in 0..2 {
        t = ts - (seph.af0 + seph.af1 * t);
    }
    seph.af0 + seph.af1 * t
}

/// SBAS ephemeris position/clock. fidelity: seph2pos.
pub fn seph2pos(time: Gtime, seph: &Seph) -> SatPos {
    let t = time.timediff(&seph.t0);
    let mut rs = [0.0; 3];
    for i in 0..3 {
        rs[i] = seph.pos[i] + seph.vel[i] * t + seph.acc[i] * t * t / 2.0;
    }
    SatPos {
        rs,
        dts: seph.af0 + seph.af1 * t,
        var: var_uraeph(NavSys::Sbs, seph.sva),
    }
}

/// GLONASS satellite clock bias. fidelity: geph2clk
pub fn geph2clk(time: Gtime, geph: &Geph) -> f64 {
    let ts = time.timediff(&geph.toe);
    let mut t = ts;
    for _ in 0..2 {
        t = ts - (-geph.taun + geph.gamn * t);
    }
    -geph.taun + geph.gamn * t
}

#[cfg(test)]
mod tests {
    use super::*;

    // fixture generated from the C reference (tests/reference): real GPS G01 record
    // filled by Task 12 harness; structural self-consistency tests live here.

    #[test]
    fn kepler_converges_and_position_plausible() {
        let mut eph = Eph::default();
        eph.sat = 1;
        eph.week = 2309;
        eph.a = 5153.7954775f64.powi(2);
        eph.e = 0.01;
        eph.m0 = 1.0;
        eph.i0 = 0.97;
        eph.omg = 0.5;
        eph.omg0 = 1.2;
        eph.omgd = -8.0e-9;
        eph.deln = 4.5e-9;
        eph.toe = Gtime::gpst(2309, 259200.0);
        eph.toc = eph.toe;
        eph.toes = 259200.0;
        let sp = satpos_eph(eph.toe, &eph);
        let r_norm = (sp.rs[0].powi(2) + sp.rs[1].powi(2) + sp.rs[2].powi(2)).sqrt();
        // orbital radius within the Keplerian ellipse band a(1-e)..a(1+e)
        let a = 5153.7954775f64.powi(2);
        assert!(
            r_norm > a * 0.99 - 100.0 && r_norm < a * 1.01 + 100.0,
            "r={r_norm} a={a}"
        );
        assert!(sp.dts.abs() < 1e-3);
    }

    #[test]
    fn glonass_deq_r2_accumulates_upstream_reverse_order() {
        /* fidelity: upstream deq uses dot(x,x,3), whose accumulation runs
        backwards. Scaling this vector by a power of two preserves the rounding
        split at realistic orbital magnitude. */
        let x = [
            21524.316947159637,
            1.5127722609537264,
            21603216.251403164,
            0.0,
            0.0,
            0.0,
        ];
        let mut xdot = [0.0; 6];
        deq(&x, &mut xdot, &[0.0; 3]);
        assert_eq!(xdot[5], -8.53841643458212229e-1);
    }

    #[test]
    fn gpst_week_boundary_is_continuous() {
        // end of week 2309 to start of 2310: 800 s to end + 100 s in = 900 s
        let a = Gtime::gpst(2309, 604000.0);
        let b = Gtime::gpst(2310, 100.0);
        assert!((b.timediff(&a) - 900.0).abs() < 1e-9);
    }

    #[test]
    fn var_uraeph_out_of_range_matches_upstream_without_panic() {
        assert_eq!(var_uraeph(NavSys::Gps, 15), 6144.0f64.powi(2));
        assert_eq!(var_uraeph(NavSys::Gps, -1), 6144.0f64.powi(2));
    }

    #[test]
    fn satpos_continuous_over_short_interval() {
        let mut eph = Eph::default();
        eph.sat = 1;
        eph.a = 5153.7954775f64.powi(2);
        eph.e = 0.01;
        eph.m0 = 1.0;
        eph.i0 = 0.97;
        eph.omg0 = 1.2;
        eph.omgd = -8.0e-9;
        eph.deln = 4.5e-9;
        eph.week = 2309;
        eph.toe = Gtime::gpst(2309, 604000.0);
        eph.toc = eph.toe;
        eph.toes = 604000.0;
        let sp0 = satpos_eph(eph.toe, &eph);
        let sp1 = satpos_eph(eph.toe.timeadd(400.0), &eph);
        let jump = ((sp1.rs[0] - sp0.rs[0]).powi(2)
            + (sp1.rs[1] - sp0.rs[1]).powi(2)
            + (sp1.rs[2] - sp0.rs[2]).powi(2))
        .sqrt();
        // GPS orbital speed ~3.9 km/s: 400 s moves at most ~1600 km along track
        assert!(jump < 1.8e6, "jump={jump}");
        assert!(jump > 1.0e6, "suspiciously static jump={jump}");
    }
}
