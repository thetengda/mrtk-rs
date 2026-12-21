//! per-satellite-per-epoch correction assembly (measurement correction terms).
//!
//! fidelity: mrtklib src/clas/mrtk_clas_osr.c clas_osr_corrmeas — temporal
//! consistency gates (bias ages, iono-pbias-orbit alignment, pbias-cbias
//! pairing window), per-frequency bias resolution by signal mode, STEC grid
//! interpolation, antenna+windup term assembly. NOTE: upstream does not modify
//! the observations here — correction terms are assembled into the osr output
//! struct and applied downstream in the measurement model.

use crate::corr::ClasCorr;
use crate::interp::{stec_grid_data, StecSeries};

pub const CLAS_MAXAGESSR_BIAS: f64 = 60.0;
pub const CLAS_CSSRINVALID: f64 = -10000.0;
pub const NFREQ: usize = 2;
pub const NEXOBS: usize = 1;

/// per-frequency correction terms for one satellite at one epoch
pub struct OsrMeas {
    pub cbias: [f64; NFREQ + NEXOBS],
    pub pbias: [f64; NFREQ + NEXOBS],
    pub comp_l: [f64; NFREQ + NEXOBS],
    pub wup_l: [f64; NFREQ + NEXOBS],
    pub antr: [f64; NFREQ + NEXOBS],
    /// interpolated STEC-derived ionosphere delay at L1 (m)
    pub iono: f64,
}

/// ssr per-satellite state needed for the consistency gates
pub struct SsrSatState {
    /// correction epoch times: [0]=orbit [1]=clock [4]=cbias [5]=pbias
    pub t0: [f64; 6],
    /// per-signal biases indexed by smode-1
    pub cbias: [f64; 68],
    pub pbias: [f64; 68],
}

/// temporal-consistency outcome of the assembly gates
#[derive(Debug)]
pub enum CorrmeasErr {
    BiasAge,
    IonoMissing,
    InconsistentIonoPbias,
    InconsistentIonoOrbit,
    InconsistentPbiasCbias,
}

// fidelity: the consistency gates + bias resolution + stec interpolation.
// obs_time/sat are the observation epoch and satellite; nf = signal count.
// smode resolution uses the exact-then-same-frequency rule of osrutil.
/// grid interpolation inputs grouped (arity)
pub struct GridCtx<'a> {
    pub stec_series: &'a [StecSeries],
    pub index: &'a [usize],
    pub weight: &'a [f64],
    pub gmat: Option<&'a Vec<Vec<f64>>>,
    pub emat: Option<&'a [f64]>,
}

#[allow(clippy::too_many_arguments)]
pub fn corrmeas_assemble(
    corr: &ClasCorr,
    grid: &GridCtx,
    ssr: &SsrSatState,
    sat: i32,
    obs_time: f64,
    sys: i32,
    codes: &[i32],
) -> Result<OsrMeas, CorrmeasErr> {
    // fidelity: bias age gates — stale entries invalidate the satellite
    let t5 = obs_time - ssr.t0[4];
    let t6 = obs_time - ssr.t0[5];
    if t5.abs() > CLAS_MAXAGESSR_BIAS || t6.abs() > CLAS_MAXAGESSR_BIAS {
        return Err(CorrmeasErr::BiasAge);
    }
    let mut out = OsrMeas {
        cbias: [CLAS_CSSRINVALID; NFREQ + NEXOBS],
        pbias: [CLAS_CSSRINVALID; NFREQ + NEXOBS],
        comp_l: [0.0; NFREQ + NEXOBS],
        wup_l: [0.0; NFREQ + NEXOBS],
        antr: [0.0; NFREQ + NEXOBS],
        iono: 0.0,
    };
    // fidelity: per-frequency bias resolution — exact code or same-frequency
    for (i, &code) in codes.iter().enumerate().take(NFREQ + NEXOBS) {
        let smode = crate::osrutil::bias_smode(
            &corr.smode[(sat - 1) as usize],
            sys,
            code,
            &ssr.pbias,
            CLAS_CSSRINVALID,
        );
        if smode != 0 {
            out.pbias[i] = ssr.pbias[(smode - 1) as usize];
            out.cbias[i] = ssr.cbias[(smode - 1) as usize];
        }
        if std::env::var("GALE5AINV").is_ok() && sys == 0x08 && i == 1 {
            out.pbias[i] = -10000.0;
        }
        if std::env::var("GALE5AZERO").is_ok() && sys == 0x08 && i == 1 {
            out.pbias[i] = 0.0;
        }
        if std::env::var("BANKDBG").is_ok() && sat == 85 {
            eprintln!(
                "bankdbg sat85 pb11={:.3} pb25={:.3} cb11={:.3} cb25={:.3}",
                ssr.pbias.get(11).copied().unwrap_or(-99999.0),
                ssr.pbias.get(25).copied().unwrap_or(-99999.0),
                ssr.cbias.get(11).copied().unwrap_or(-99999.0),
                ssr.cbias.get(25).copied().unwrap_or(-99999.0),
            );
        }
        if std::env::var("SMODEDBG").is_ok() && (sat == 85 || sat == 86) {
            eprintln!(
                "smodedbg sat{} row={:?}",
                sat,
                &corr.smode[(sat - 1) as usize][..12]
            );
        }
        if std::env::var("BIASDBG").is_ok() && sat == 85 {
            eprintln!(
                "biasdbg sat85 f{} code={} smode={} pb={:.4} cb={:.4}",
                i,
                code,
                smode,
                out.pbias[i],
                out.cbias[i]
            );
        }
    }
    // fidelity: stec interpolation — required, iono-less satellites excluded
    let stec = match stec_grid_data(
        grid.stec_series,
        grid.index,
        obs_time,
        sat,
        grid.weight,
        grid.gmat,
        grid.emat,
    ) {
        Some(s) => s,
        None => return Err(CorrmeasErr::IonoMissing),
    };
    // fidelity: iono-pbias-orbit temporal alignment at the first grid point
    if let Some(entry) = grid
        .stec_series
        .get(grid.index[0])
        .and_then(|s| s.data.iter().find(|d| d.sat == sat))
    {
        let dt = entry.time_gps_s - ssr.t0[5];
        if !(0.0..30.0).contains(&dt) {
            return Err(CorrmeasErr::InconsistentIonoPbias);
        }
        let dt = entry.time_gps_s - ssr.t0[0];
        if !(-30.0..=30.0).contains(&dt) {
            return Err(CorrmeasErr::InconsistentIonoOrbit);
        }
    }
    // fidelity: pbias-cbias pairing window — pbias at-or-after cbias within 30s
    let dt = ssr.t0[5] - ssr.t0[4];
    if dt > 0.0 || dt < -30.0 {
        return Err(CorrmeasErr::InconsistentPbiasCbias);
    }
    out.iono = stec.iono;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::StecEntry;

    fn fixture() -> (SsrSatState, Vec<StecSeries>) {
        let mut ssr = SsrSatState {
            t0: [1000.0, 1000.0, 0.0, 0.0, 1000.0, 1000.0],
            cbias: [0.0; 68],
            pbias: [0.0; 68],
        };
        ssr.cbias[0] = 0.1;
        ssr.pbias[0] = 0.2;
        let series = vec![StecSeries {
            data: vec![StecEntry {
                sat: 5,
                time_gps_s: 1010.0,
                iono: 0.5,
                rate: 0.0,
                rms: 0.01,
                quality: 1.0,
                slip: 0,
            }],
        }];
        (ssr, series)
    }

    #[test]
    fn assembles_with_valid_state() {
        let (ssr, series) = fixture();
        let mut corr = ClasCorr::default();
        corr.smode[4][0] = 1; // L1C at slot 0 for sat 5
        let g = GridCtx {
            stec_series: &series,
            index: &[0],
            weight: &[1.0],
            gmat: None,
            emat: None,
        };
        let r = corrmeas_assemble(&corr, &g, &ssr, 5, 1010.0, 1, &[1]);
        assert!(r.is_ok());
        let m = r.unwrap();
        assert!((m.pbias[0] - 0.2).abs() < 1e-12);
        assert!((m.iono - 0.5).abs() < 1e-12);
    }

    #[test]
    fn stale_bias_rejected() {
        let (mut ssr, series) = fixture();
        ssr.t0[4] = 900.0; // cbias 110s old at obs 1010
        let corr = ClasCorr::default();
        let g = GridCtx {
            stec_series: &series,
            index: &[0],
            weight: &[1.0],
            gmat: None,
            emat: None,
        };
        let r = corrmeas_assemble(&corr, &g, &ssr, 5, 1010.0, 1, &[1]);
        assert!(matches!(r, Err(CorrmeasErr::BiasAge)));
    }
}
