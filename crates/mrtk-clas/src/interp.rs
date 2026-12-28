//! STEC/troposphere spatial interpolation over the correction snapshot.
//!
//! fidelity: mrtklib src/clas/mrtk_clas_grid.c — stec_data/clas_stec_grid_data/
//! trop_data. Two interpolation paths: exact 4-point inverse-distance matrix
//! (Gmat/Emat Gram-style) and the weighted-average fallback.

/// MAXAGESSR for iono/trop entries (fidelity: upstream constants)
pub const MAXAGESSR_IONO: f64 = 120.0; // fidelity: mrtk_clas_grid.c — 120s with rate extrapolation covers network-rotation gaps
pub const MAXAGESSR_TROP: f64 = 120.0;

/// per-satellite STEC entry at one grid point
#[derive(Clone, Copy, Default)]
pub struct StecEntry {
    pub sat: i32,
    pub time_gps_s: f64,
    pub iono: f64,
    pub rate: f64,
    pub rms: f64,
    pub quality: f64,
    pub slip: i32,
}

/// one grid point's STEC series
#[derive(Clone, Default)]
pub struct StecSeries {
    pub data: Vec<StecEntry>,
}

// fidelity: stec_data — locate the satellite entry, age-check, extrapolate by rate
fn stec_data(series: &StecSeries, time: f64, sat: i32) -> Option<(f64, f64, f64, i32)> {
    if series.data.is_empty() {
        return None;
    }
    let e = match series.data.iter().find(|d| d.sat == sat) {
        Some(e) => e,
        None => {
            if std::env::var("STECWHY_DEBUG").is_ok() {
                let have: Vec<String> = series.data.iter().map(|d| d.sat.to_string()).collect();
                eprintln!(
                    "stecwhy sat{} no-sat-in-series n={} have={}",
                    sat,
                    series.data.len(),
                    have.join(",")
                );
            }
            return None;
        }
    };
    let tt = time - e.time_gps_s;
    if tt.abs() > MAXAGESSR_IONO {
        if std::env::var("STECWHY_DEBUG").is_ok() {
            eprintln!("stecwhy sat{} age tt={:.0}", sat, tt);
        }
        return None;
    }
    Some((e.iono + e.rate * tt, e.rate, e.rms, e.slip))
}

/// interpolation outcome
pub struct StecInterp {
    pub iono: f64,
    pub rate: f64,
    pub var: f64,
    pub slip: bool,
}

// fidelity: clas_stec_grid_data — n==1 direct, n==4 Gram-matrix path, else
// weighted average. slip anywhere propagates to the caller.
pub fn stec_grid_data(
    series: &[StecSeries],
    index: &[usize],
    time: f64,
    sat: i32,
    weight: &[f64],
    gmat: Option<&Vec<Vec<f64>>>,
    emat: Option<&[f64]>,
) -> Option<StecInterp> {
    let n = index.len();
    if n == 0 {
        return None;
    }
    let mut slip_any = false;
    let mut ionos = vec![0.0; n];
    let mut rates = vec![0.0; n];
    let mut rmss = vec![0.0; n];
    for (i, &idx) in index.iter().enumerate() {
        let (iono, rate, rms, slip) = stec_data(series.get(idx)?, time, sat)?;
        ionos[i] = iono;
        rates[i] = rate;
        rmss[i] = rms;
        if slip != 0 {
            slip_any = true;
        }
    }
    if n == 1 {
        return Some(StecInterp {
            iono: ionos[0],
            rate: rates[0],
            var: rmss[0] * rmss[0],
            slip: slip_any,
        });
    }
    let (mut iono, mut rate, mut var) = (0.0, 0.0, 0.0);
    if n == 4 {
        if let (Some(g), Some(e)) = (gmat, emat) {
            // fidelity: G-blend then E-evaluate — iono/rate/variance/quality
            let mut ionos_ = vec![0.0; n];
            let mut rates_ = vec![0.0; n];
            let mut sqrms_ = vec![0.0; n];
            for i in 0..n {
                for j in 0..n {
                    ionos_[i] += g[i][j] * ionos[j];
                    rates_[i] += g[i][j] * rates[j];
                    sqrms_[i] += g[i][j] * rmss[j] * rmss[j];
                }
            }
            for i in 0..4 {
                iono += e[i] * ionos_[i];
                rate += e[i] * rates_[i];
                var += e[i] * sqrms_[i];
            }
            return Some(StecInterp {
                iono,
                rate,
                var,
                slip: slip_any,
            });
        }
    }
    // fidelity: weighted average fallback
    for i in 0..n {
        iono += ionos[i] * weight[i];
        rate += rates[i] * weight[i];
        var += rmss[i] * rmss[i] * weight[i];
    }
    Some(StecInterp {
        iono,
        rate,
        var,
        slip: slip_any,
    })
}

/// troposphere zenith retrieval outcome
pub struct TropZd {
    pub ztd: f64,
    pub zwd: f64,
    pub quality: f64,
}

// fidelity: trop_data — normalize grid ztd/zwd by the MOPS seasonal vertical
// delays (Tdv/Twv) so interpolation operates on scale-free ratios. caller
// re-multiplies at the user location.
pub fn trop_data_ratio(
    ztd_raw: f32,
    zwd_raw: f32,
    time_since_entry: f64,
    tdvd: f64,
    twvd: f64,
) -> Option<(f64, f64)> {
    if time_since_entry.abs() > MAXAGESSR_TROP {
        return None;
    }
    if ztd_raw <= -9999.0 || zwd_raw <= -9999.0 {
        return None;
    }
    // fidelity: upstream zwdd_t stores ztd/zwd as float. The subtraction is
    // therefore performed in f32 before promotion to the double division;
    // subtracting after f64 promotion invents bits the C oracle never had.
    Some((((ztd_raw - zwd_raw) as f64) / tdvd, (zwd_raw as f64) / twvd))
}

// ---------------------------------------------------------------------------
// MOPS seasonal meteorology + troposphere vertical delays
// fidelity: mrtklib src/clas/mrtk_clas_grid.c get_mops/get_Tdv/get_Twv/get_stTv

/// MOPS seasonal lookup — pressure/temp/water-vapor/lapse rates interpolated
/// in latitude and seasonal phase. returns (p0 mbar, t0 K, e0 mbar, beta0, lambda0)
pub fn get_mops(lat_rad: f64, doy: f64) -> Option<(f64, f64, f64, f64, f64)> {
    let latdeg = lat_rad.to_degrees().abs(); // hemispheres symmetric via the seasonal phase
    let dmin = 28.0f64;
    let interval = [15.0, 30.0, 45.0, 60.0, 75.0];
    let p_ave = [1013.25, 1017.25, 1015.75, 1011.75, 1013.00];
    let t_ave = [299.65, 294.15, 283.15, 272.15, 263.65];
    let w_ave = [26.31, 21.79, 11.66, 6.78, 4.11];
    let tl_ave = [6.30e-3, 6.05e-3, 5.58e-3, 5.39e-3, 4.53e-3];
    let wl_ave = [2.77, 3.15, 2.57, 1.81, 1.55];
    let p_s = [0.00, -3.75, -2.25, -1.75, -0.50];
    let t_s = [0.00, 7.00, 11.00, 15.00, 14.50];
    let w_s = [0.00, 8.85, 7.24, 5.36, 3.39];
    let tl_s = [0.00e-3, 0.25e-3, 0.32e-3, 0.81e-3, 0.62e-3];
    let wl_s = [0.00, 0.33, 0.46, 0.74, 0.30];
    let cosv = (2.0 * std::f64::consts::PI * (doy - dmin) / 365.25).cos();
    let row = |ave: &[f64; 5], sea: &[f64; 5], i: usize| ave[i] - sea[i] * cosv;
    if !(15.0..=75.0).contains(&latdeg) {
        return None;
    }
    // bracketing rows + linear interpolation in latitude
    let (k, frac) = if latdeg <= 15.0 {
        (0usize, 0.0f64)
    } else if latdeg >= 75.0 {
        (3, 1.0)
    } else {
        let mut k = 0;
        for i in 0..4 {
            if latdeg >= interval[i] && latdeg < interval[i + 1] {
                k = i;
                break;
            }
        }
        (k, (latdeg - interval[k]) / (interval[k + 1] - interval[k]))
    };
    let lerp = |ave: &[f64; 5], sea: &[f64; 5]| {
        let a = row(ave, sea, k);
        let b = row(ave, sea, (k + 1).min(4));
        a + (b - a) * frac
    };
    Some((
        lerp(&p_ave, &p_s),
        lerp(&t_ave, &t_s),
        lerp(&w_ave, &w_s),
        lerp(&tl_ave, &tl_s),
        lerp(&wl_ave, &wl_s),
    ))
}

// fidelity: get_Tdv — dry vertical delay scale
pub fn get_tdv(lat_rad: f64, hs: f64, ps: f64) -> f64 {
    2.2768 / (1.0 - 0.00266 * (2.0 * lat_rad).cos() - 2.8e-7 * hs) * ps * 0.001
}

// fidelity: get_Twv — wet vertical delay scale
pub fn get_twv(ts: f64, es: f64) -> f64 {
    2.2768 * (1255.0 / ts + 0.05) * es * 0.001
}

/// surface vertical delay scales at the user location
/// fidelity: get_stTv — MOPS seasonal surface values extrapolated to height
pub fn get_sttv(doy: f64, lat_rad: f64, hs_ell: f64, hg_geoid: f64) -> Option<(f64, f64)> {
    let (p0, t0_, e0, beta0, lambda0) = get_mops(lat_rad, doy)?;
    let g = 9.80665f64;
    let rd = 287.0537625f64;
    let hs = hs_ell - hg_geoid;
    let ts = t0_ - beta0 * hs;
    let ps = p0 * (1.0 - beta0 * hs / t0_).powf(g / (rd * beta0));
    let mut es = e0 * (1.0 - beta0 * hs / t0_).powf((lambda0 + 1.0) * g / (rd * beta0));
    // saturation vapor pressure cap
    let t0k = 273.15f64;
    let tc = ts - t0k;
    let et = 6.11 * (ts / t0k).powf(-5.3) * (25.2 * tc / ts).exp();
    if es > et {
        es = et;
    }
    // fidelity: upstream get_stTv recomposes the ellipsoidal height for the
    // dry-delay gravity/height term as Hs+hg after Hs=hs-hg, rather than using
    // the orthometric Hs. Keep the recomposition (not hs_ell) for bit-level
    // floating-point association parity.
    Some((get_tdv(lat_rad, hs + hg_geoid, ps), get_twv(ts, es)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mops_midlat_reasonable() {
        let (p, t, _e, beta, _l) = get_mops(35.0f64.to_radians(), 100.0).unwrap();
        assert!((1011.0..=1018.0).contains(&p), "p {p}");
        assert!((270.0..=300.0).contains(&t), "t {t}");
        assert!((0.004..=0.007).contains(&beta), "beta {beta}");
    }

    #[test]
    fn sttv_positive_scales() {
        let (tdv, twv) = get_sttv(100.0, 35.0f64.to_radians(), 50.0, 30.0).unwrap();
        // dry zenith ~2.3m at sea level, wet ~0.1-0.2m
        assert!((2.2..=2.4).contains(&tdv), "tdv {tdv}");
        assert!((0.0..=0.4).contains(&twv), "twv {twv}");
    }
}

// ---------------------------------------------------------------------------
// troposphere grid interpolation
// fidelity: mrtklib src/clas/mrtk_clas_grid.c clas_trop_grid_data — same
// Gram/weighted dual-path shape as the STEC interpolation; valid-count
// propagates to the tbrk break flag

/// per-grid-point trop series (normalized ratios per trop_data)
#[derive(Clone, Default)]
pub struct TropSeries {
    /// (time_gps_s, ztd_ratio, zwd_ratio, quality, valid)
    pub data: Vec<(f64, f64, f64, f64, bool)>,
}

pub struct TropInterp {
    pub ztd: f64,
    pub zwd: f64,
    /// true when fewer than all grid points had valid data (upstream tbrk)
    pub brk: bool,
}

// fidelity: clas_trop_grid_data
pub fn trop_grid_data(
    series: &[TropSeries],
    index: &[usize],
    time: f64,
    weight: &[f64],
    gmat: Option<&Vec<Vec<f64>>>,
    emat: Option<&[f64]>,
) -> Option<TropInterp> {
    let n = index.len();
    if n == 0 {
        return None;
    }
    let mut zwds = vec![0.0; n];
    let mut ztds = vec![0.0; n];
    let mut valid_count = 0usize;
    for (i, &idx) in index.iter().enumerate() {
        let s = series.get(idx)?;
        let e = s.data.first()?;
        let tt = time - e.0;
        if tt.abs() > MAXAGESSR_TROP {
            return None;
        }
        ztds[i] = e.1;
        zwds[i] = e.2;
        if e.4 {
            valid_count += 1;
        }
    }
    let (mut ztd, mut zwd) = (0.0, 0.0);
    if n == 1 {
        return Some(TropInterp {
            ztd: ztds[0],
            zwd: zwds[0],
            brk: valid_count < n,
        });
    }
    if n == 4 {
        if let (Some(g), Some(e)) = (gmat, emat) {
            let mut ztds_ = vec![0.0; n];
            let mut zwds_ = vec![0.0; n];
            for i in 0..n {
                for j in 0..n {
                    ztds_[i] += g[i][j] * ztds[j];
                    zwds_[i] += g[i][j] * zwds[j];
                }
            }
            for i in 0..4 {
                ztd += e[i] * ztds_[i];
                zwd += e[i] * zwds_[i];
            }
            return Some(TropInterp {
                ztd,
                zwd,
                brk: valid_count < n,
            });
        }
    }
    for i in 0..n {
        zwd += zwds[i] * weight[i];
        ztd += ztds[i] * weight[i];
    }
    Some(TropInterp {
        ztd,
        zwd,
        brk: valid_count < n,
    })
}
