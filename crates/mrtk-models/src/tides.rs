//! Solid earth tide displacement. fidelity: mrtk_tides.c tide_pl/tide_solid/tidedisp
//! (non-IERS branch; ocean tide loading and pole tide are separate opt bits, gated).
use crate::astro::sunmoonpos;
use mrtk_core::time::Gtime;

const GME: f64 = 3.986004415e14;
const GMS: f64 = 1.327124e20;
const GMM: f64 = 4.902801e12;
const RE_WGS84: f64 = 6378137.0;

fn dot3_upstream(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    // fidelity: upstream dot() accumulates from the last element backwards.
    a[2] * b[2] + a[1] * b[1] + a[0] * b[0]
}

fn norm3_upstream(v: &[f64; 3]) -> f64 {
    // fidelity: upstream norm() delegates to dot().
    dot3_upstream(v, v).sqrt()
}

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
    let r = norm3_upstream(rp);
    if r <= 0.0 {
        return;
    }
    let ep = [rp[0] / r, rp[1] / r, rp[2] / r];
    let k2 = gmp / GME * (RE_WGS84 * RE_WGS84) * (RE_WGS84 * RE_WGS84) / (r * r * r);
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
    let a = dot3_upstream(&ep, eu);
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
/// erp/odisp unhandled bits are the caller's responsibility; this implementation handles opt bits 1/8
pub fn tidedisp_solid(tutc: Gtime, rr: &[f64; 3], opt: i32, erpv: &[f64; 3]) -> [f64; 3] {
    let r = norm3_upstream(rr);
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
        let tut = tutc.timeadd(erpv[2]);
        let denu = tide_pole(tut, &pos, erpv);
        for i in 0..3 {
            dr[i] += e[i * 3] * denu[0] + e[i * 3 + 1] * denu[1] + e[i * 3 + 2] * denu[2];
        }
    }
    dr
}

/// fidelity: mrtk_tides.c tidedisp ERP object lane — interpolate ERP at
/// utc2gpst(tutc), leave the five-value erpv zero when unavailable, then use
/// xp/yp/ut1-utc in sun/moon rotation, polar motion and ocean/pole epoch.
pub fn tidedisp_erp(
    tutc: Gtime,
    rr: &[f64; 3],
    opt: i32,
    erp: Option<&mrtk_io::erp::Erp>,
    odisp: Option<&[f64]>,
) -> [f64; 3] {
    let mut erpv = [0.0; 3];
    if let Some(erp) = erp {
        if let Some(v) = mrtk_io::erp::geterp(erp, tutc.utc2gpst()) {
            erpv = [v[0], v[1], v[2]];
        }
    }
    /* fidelity: upstream gates pole tide on a non-NULL ERP object, even
    though solid tides and the time shift use only the zero-padded erpv. */
    let opt_eff = if erp.is_some() { opt } else { opt & !4 };
    tidedisp(tutc, rr, opt_eff, &erpv, odisp)
}

/// full tidal displacement in ecef. fidelity: mrtk_tides.c tidedisp —
/// opt bits 1=solid, 2=ocean loading, 4=pole, accumulated in upstream order.
/// `odisp` is the station BLQ harmonic array; grid-interpolated OTL callers
/// synthesize the displacement separately and therefore pass None here.
pub fn tidedisp(
    tutc: Gtime,
    rr: &[f64; 3],
    opt: i32,
    erpv: &[f64; 3],
    odisp: Option<&[f64]>,
) -> [f64; 3] {
    let tut = tutc.timeadd(erpv[2]);
    let mut dr = [0.0; 3];
    let r = norm3_upstream(rr);
    if r <= 0.0 {
        return dr;
    }
    let pos = [(rr[2] / r).asin(), rr[1].atan2(rr[0])];
    let e = xyz2enu2(&pos);
    if opt & 1 != 0 {
        let (rs, rm, gmst) = sunmoonpos(tutc, erpv);
        let drt = tide_solid(&rs, &rm, &pos, &e, gmst, opt);
        for i in 0..3 {
            dr[i] += drt[i];
        }
    }
    if opt & 2 != 0 {
        if let Some(odisp) = odisp {
            let denu = tide_oload(tut, odisp);
            for i in 0..3 {
                dr[i] += e[i * 3] * denu[0] + e[i * 3 + 1] * denu[1] + e[i * 3 + 2] * denu[2];
            }
        }
    }
    if opt & 4 != 0 {
        let denu = tide_pole(tut, &pos, erpv);
        for i in 0..3 {
            dr[i] += e[i * 3] * denu[0] + e[i * 3 + 1] * denu[1] + e[i * 3 + 2] * denu[2];
        }
    }
    dr
}

/// rotate a geocentric east/north/up displacement into ECEF using upstream
/// xyz2enu row ordering. CLAS grid OTL is evaluated in ENU and accumulated by
/// the caller, mirroring matmul("TN",E,denu) in tidedisp/ocean_tide_clasgrid.
pub fn enu2ecef_geocentric(rr: &[f64; 3], denu: &[f64; 3]) -> [f64; 3] {
    let r = norm3_upstream(rr);
    if r <= 0.0 {
        return [0.0; 3];
    }
    let pos = [(rr[2] / r).asin(), rr[1].atan2(rr[0])];
    let e = xyz2enu2(&pos);
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = e[i * 3] * denu[0] + e[i * 3 + 1] * denu[1] + e[i * 3 + 2] * denu[2];
    }
    out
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

// ---------------------------------------------------------------------------
// fidelity: tide_oload — ocean tide loading displacement from BLQ amplitudes.
/// angular-argument harmonic synthesis over the 11 standard constituents.
/// odisp layout: [11 constituents × 6] per site — (amp radial/west/south,
/// phase radial/west/south) exactly as BLQ columns M2 S2 N2 K2 K1 O1 P1 Q1 MF MM SSA
#[allow(clippy::needless_range_loop)]
pub fn tide_oload(tutc: Gtime, odisp: &[f64]) -> [f64; 3] {
    const D2R: f64 = std::f64::consts::PI / 180.0;
    const ARGS: [[f64; 5]; 11] = [
        [1.40519e-4, 2.0, -2.0, 0.0, 0.00],
        [1.45444e-4, 0.0, 0.0, 0.0, 0.00],
        [1.37880e-4, 2.0, -3.0, 1.0, 0.00],
        [1.45842e-4, 2.0, 0.0, 0.0, 0.00],
        [0.72921e-4, 1.0, 0.0, 0.0, 0.25],
        [0.67598e-4, 1.0, -2.0, 0.0, -0.25],
        [0.72523e-4, -1.0, 0.0, 0.0, -0.25],
        [0.64959e-4, 1.0, -3.0, 1.0, -0.25],
        [0.53234e-5, 0.0, 2.0, 0.0, 0.00],
        [0.26392e-5, 0.0, 1.0, -1.0, 0.00],
        [0.03982e-5, 2.0, 0.0, 0.0, 0.00],
    ];
    let ep = mrtk_core::time::time2epoch(tutc);
    let fday = ep[3] * 3600.0 + ep[4] * 60.0 + ep[5];
    // days since 1975-01-01 (epoch2time difference in days + 1)
    let y0 = mrtk_core::time::epoch2time(&[1975.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    let yd = mrtk_core::time::epoch2time(&[ep[0], ep[1], ep[2], 0.0, 0.0, 0.0]);
    let days = (yd.sec - y0.sec) as f64 / 86400.0 + 1.0;
    let t = (27392.500528 + 1.000000035 * days) / 36525.0;
    let t2 = t * t;
    let t3 = t2 * t;
    let a = [
        fday,
        (279.69668 + 36000.768930485 * t + 3.03e-4 * t2) * D2R,
        (270.434358 + 481267.88314137 * t - 0.001133 * t2 + 1.9e-6 * t3) * D2R,
        (334.329653 + 4069.0340329577 * t - 0.010325 * t2 - 1.2e-5 * t3) * D2R,
        2.0 * std::f64::consts::PI,
    ];
    let mut dp = [0.0f64; 3];
    for i in 0..11 {
        let mut ang = 0.0;
        for j in 0..5 {
            ang += a[j] * ARGS[i][j];
        }
        for j in 0..3 {
            let idx = j + i * 6;
            let iph = j + 3 + i * 6;
            if idx < odisp.len() && iph < odisp.len() {
                dp[j] += odisp[idx] * (ang - odisp[iph] * D2R).cos();
            }
        }
    }
    // fidelity: upstream output ordering — denu = (-dp1, -dp2, +dp0)
    [-dp[1], -dp[2], dp[0]]
}

/// BLQ ocean-loading table — per grid-position harmonic amplitudes.
/// clas_grid.blq layout: site lines with lat/lon then 11 constituent rows
/// (amplitude+phase triplets). positions keyed by (lat, lon) degrees.
pub struct Blq {
    pub entries: Vec<BlqEntry>,
}

pub struct BlqEntry {
    pub lat: f64,
    pub lon: f64,
    /// 11 constituents × 6 values (amp/phase per radial/west/south)
    pub odisp: [f64; 66],
}

pub fn read_blq(path: &std::path::Path) -> Option<Blq> {
    let text = std::fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let ln = lines[i];
        // site blocks start with a short site-name line (e.g. "  1-1")
        let trimmed = ln.trim();
        let is_site = !trimmed.is_empty()
            && !trimmed.starts_with("$$")
            && trimmed.len() <= 12
            && trimmed.chars().any(|c| c.is_ascii_digit())
            && trimmed.parse::<f64>().is_err();
        if is_site {
            // scan forward: find the lon/lat comment then read 3 amplitude rows
            // and 3 phase rows (11 values each)
            let mut coord: Option<(f64, f64)> = None;
            let mut rows: Vec<Vec<f64>> = Vec::new();
            let mut j = i + 1;
            while j < lines.len() && j < i + 12 {
                let l2 = lines[j];
                if l2.contains("lon/lat:") {
                    let nums: Vec<f64> = l2
                        .split_whitespace()
                        .filter_map(|t| t.parse().ok())
                        .collect();
                    if nums.len() >= 2 {
                        // format: lon lat height
                        coord = Some((
                            nums[nums.len() - 2 - 1.min(nums.len() - 2)],
                            nums[nums.len() - 2],
                        ));
                        // simpler: lon=first numeric after lon/lat:, lat=next
                        let tail: Vec<f64> = l2[l2.find("lon/lat:").unwrap()..]
                            .split_whitespace()
                            .filter_map(|t| t.parse().ok())
                            .collect();
                        if tail.len() >= 2 {
                            coord = Some((tail[0], tail[1]));
                        }
                    }
                } else if !l2.trim_start().starts_with("$$") {
                    let nums: Vec<f64> = l2
                        .split_whitespace()
                        .filter_map(|t| t.parse().ok())
                        .collect();
                    if nums.len() == 11 {
                        rows.push(nums);
                    }
                }
                if rows.len() == 6 && coord.is_some() {
                    break;
                }
                j += 1;
            }
            if let (Some((lon, lat)), true) = (coord, rows.len() == 6) {
                // rows 0-2 amplitudes (radial, EW, NS), rows 3-5 phases —
                // upstream odisp layout: constituent-major (comp + c*6) with
                // comp order radial/west/south — BLQ EW positive west, NS
                // positive south per the header (up/south/west positive)
                let mut odisp = [0.0f64; 66];
                for c in 0..11 {
                    odisp[c * 6] = rows[0][c]; // amp radial
                    odisp[1 + c * 6] = rows[1][c]; // amp west
                    odisp[2 + c * 6] = rows[2][c]; // amp south
                    odisp[3 + c * 6] = rows[3][c]; // phase radial
                    odisp[4 + c * 6] = rows[4][c]; // phase west
                    odisp[5 + c * 6] = rows[5][c]; // phase south
                }
                entries.push(BlqEntry { lat, lon, odisp });
            }
            i = (j + 1).max(i + 1);
        } else {
            i += 1;
        }
    }
    if entries.is_empty() {
        None
    } else {
        Some(Blq { entries })
    }
}
