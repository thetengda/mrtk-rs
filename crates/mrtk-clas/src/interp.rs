//! STEC/troposphere spatial interpolation over the correction snapshot.
//!
//! fidelity: mrtklib src/clas/mrtk_clas_grid.c — stec_data/clas_stec_grid_data/
//! trop_data. Two interpolation paths: exact 4-point inverse-distance matrix
//! (Gmat/Emat Gram-style) and the weighted-average fallback.

/// MAXAGESSR for iono/trop entries (fidelity: upstream constants)
pub const MAXAGESSR_IONO: f64 = 60.0;
pub const MAXAGESSR_TROP: f64 = 60.0;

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
    let e = series.data.iter().find(|d| d.sat == sat)?;
    let tt = time - e.time_gps_s;
    if tt.abs() > MAXAGESSR_IONO {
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
    ztd_raw: f64,
    zwd_raw: f64,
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
    Some(((ztd_raw - zwd_raw) / tdvd, zwd_raw / twvd))
}
