//! Solid earth tide displacement. fidelity: mrtk_tides.c tide_pl/tide_solid/tidedisp
//! (non-IERS branch; ocean tide loading and pole tide are separate opt bits, gated).
use crate::astro::sunmoonpos;
use mrtk_core::time::Gtime;

const GME: f64 = 3.986004415e14;
const GMS: f64 = 1.327124e20;
const GMM: f64 = 4.902801e12;
const RE_WGS84: f64 = 6378137.0;

// fidelity: upstream xyz2enu RAW memory fill order. NOTE this is the transpose of
// mrtk-core's layout — the core version pairs with its own multiply convention in
// ecef2enu/enu2ecef, but tidedisp accesses raw elements E[2]/E[5]/E[8] (the up vector),
// which requires upstream's exact fill order.
fn xyz2enu2(pos: &[f64; 2]) -> [f64; 9] {
    let sinp = pos[0].sin();
    let cosp = pos[0].cos();
    let sinl = pos[1].sin();
    let cosl = pos[1].cos();
    [
        -sinl,
        -sinp * cosl,
        cosp * cosl,
        cosl,
        -sinp * sinl,
        cosp * sinl,
        0.0,
        cosp,
        sinp,
    ]
}

/// fidelity: tide_pl — point-mass tide displacement, degree 2+3 in/out of phase
fn tide_pl(eu: &[f64; 3], rp: &[f64; 3], gmp: f64, pos: &[f64; 2], dr: &mut [f64; 3]) {
    const H3: f64 = 0.292;
    const L3: f64 = 0.015;
    let r = (rp[0] * rp[0] + rp[1] * rp[1] + rp[2] * rp[2]).sqrt();
    if r <= 0.0 {
        return;
    }
    let ep = [rp[0] / r, rp[1] / r, rp[2] / r];
    let k2 = gmp / GME * RE_WGS84.powi(4) / r.powi(3);
    let k3 = k2 * RE_WGS84 / r;
    let latp = ep[2].asin();
    let lonp = ep[1].atan2(ep[0]);
    let cosp = latp.cos();
    let sinl = pos[0].sin();
    let cosl = pos[0].cos();

    // step1 in phase (degree 2)
    let p = (3.0 * sinl * sinl - 1.0) / 2.0;
    let h2 = 0.6078 - 0.0006 * p;
    let l2 = 0.0847 + 0.0002 * p;
    let a = ep[0] * eu[0] + ep[1] * eu[1] + ep[2] * eu[2];
    let mut dp = k2 * 3.0 * l2 * a;
    let mut du = k2 * (h2 * (1.5 * a * a - 0.5) - 3.0 * l2 * a * a);

    // degree 3
    dp += k3 * L3 * (7.5 * a * a - 1.5);
    du += k3 * (H3 * (2.5 * a * a * a - 1.5 * a) - L3 * (7.5 * a * a - 1.5) * a);

    // step1 out of phase (only radial)
    du +=
        3.0 / 4.0 * 0.0025 * k2 * (2.0 * latp).sin() * (2.0 * pos[0]).sin() * (pos[1] - lonp).sin();
    du += 3.0 / 4.0 * 0.0022 * k2 * cosp * cosp * cosl * cosl * (2.0 * (pos[1] - lonp)).sin();

    dr[0] += dp * ep[0] + du * eu[0];
    dr[1] += dp * ep[1] + du * eu[1];
    dr[2] += dp * ep[2] + du * eu[2];
}

/// fidelity: tide_solid — sun+moon step1 plus the K1 radial frequency-domain term
fn tide_solid(
    rsun: &[f64; 3],
    rmoon: &[f64; 3],
    pos: &[f64; 2],
    e: &[f64; 9],
    gmst: f64,
    opt: i32,
) -> [f64; 3] {
    let eu = [e[2], e[5], e[8]];
    let mut dr1 = [0.0; 3];
    let mut dr2 = [0.0; 3];
    tide_pl(&eu, rsun, GMS, pos, &mut dr1);
    tide_pl(&eu, rmoon, GMM, pos, &mut dr2);

    // step2: frequency domain, only K1 radial
    let sin2l = (2.0 * pos[0]).sin();
    let du = -0.012 * sin2l * (gmst + pos[1]).sin();
    let mut dr = [
        dr1[0] + dr2[0] + du * e[2],
        dr1[1] + dr2[1] + du * e[5],
        dr1[2] + dr2[2] + du * e[8],
    ];

    // eliminate permanent deformation
    if opt & 8 != 0 {
        let sinl = pos[0].sin();
        let du = 0.1196 * (1.5 * sinl * sinl - 0.5);
        let dn = 0.0247 * sin2l;
        dr[0] += du * e[2] + dn * e[1];
        dr[1] += du * e[5] + dn * e[4];
        dr[2] += du * e[8] + dn * e[7];
    }
    dr
}

/// solid earth tide displacement (m) in ecef. fidelity: tidedisp opt&1 path —
/// erp/odisp unhandled bits are the caller's responsibility (v1: opt bit 1/8 only)
pub fn tidedisp_solid(tutc: Gtime, rr: &[f64; 3], opt: i32, erpv: &[f64; 3]) -> [f64; 3] {
    let r = (rr[0] * rr[0] + rr[1] * rr[1] + rr[2] * rr[2]).sqrt();
    if r <= 0.0 {
        return [0.0; 3];
    }
    let pos = [(rr[2] / r).asin(), rr[1].atan2(rr[0])];
    let e = xyz2enu2(&pos);
    let (rs, rm, gmst) = sunmoonpos(tutc, erpv);
    let mut dr = tide_solid(&rs, &rm, &pos, &e, gmst, opt);
    // fidelity: tidedisp opt&4 — pole tide: enu displacement rotated to ecef
    // rows of E are the east/north/up unit vectors — ecef += E-row × enu-comp
    if opt & 4 != 0 {
        let denu = tide_pole(tutc, &pos, erpv);
        for i in 0..3 {
            dr[i] += e[i * 3] * denu[0] + e[i * 3 + 1] * denu[1] + e[i * 3 + 2] * denu[2];
        }
    }
    dr
}

/// iers mean pole (mas). fidelity: iers_mean_pole — piecewise cubic/linear in
/// years since 2000-01-01
fn iers_mean_pole(tut: Gtime) -> (f64, f64) {
    let ep2000 = crate_gtime_epoch(2000, 1, 1);
    let y = tut.timediff(&ep2000) / 86400.0 / 365.25;
    if y < 3653.0 / 365.25 {
        let y2 = y * y;
        let y3 = y2 * y;
        (
            55.974 + 1.8243 * y + 0.18413 * y2 + 0.007024 * y3,
            346.346 + 1.7896 * y - 0.10729 * y2 - 0.000908 * y3,
        )
    } else {
        (23.513 + 7.6141 * y, 358.891 - 0.6287 * y)
    }
}

fn crate_gtime_epoch(y: i32, m: u32, d: u32) -> Gtime {
    mrtk_core::time::epoch2time(&[y as f64, m as f64, d as f64, 0.0, 0.0, 0.0])
}

/// pole tide displacement in enu (m). fidelity: tide_pole — erpv xp/yp in
/// radians (as2r-scaled upstream); zero erp reduces to the mean-pole term
pub fn tide_pole(tut: Gtime, pos: &[f64; 2], erpv: &[f64; 3]) -> [f64; 3] {
    const AS2R: f64 = std::f64::consts::PI / (180.0 * 3600.0);
    let (xp_bar, yp_bar) = iers_mean_pole(tut);
    let m1 = erpv[0] / AS2R - xp_bar * 1e-3;
    let m2 = -erpv[1] / AS2R + yp_bar * 1e-3;
    let cosl = pos[1].cos();
    let sinl = pos[1].sin();
    [
        9e-3 * pos[0].sin() * (m1 * sinl - m2 * cosl),
        -9e-3 * (2.0 * pos[0]).cos() * (m1 * cosl + m2 * sinl),
        -33e-3 * (2.0 * pos[0]).sin() * (m1 * cosl + m2 * sinl),
    ]
}
