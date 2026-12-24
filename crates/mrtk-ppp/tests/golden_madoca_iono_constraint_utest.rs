//! golden: upstream MADOCA-PPP L6D const_iono_corr synthetic direct-probe oracle.
//! The C oracle is a temporary probe against src/pos/mrtk_ppp_iono.c using the
//! upstream build compile definitions (NFREQ=5/NEXOBS=5); its output is encoded
//! below. The probe itself is not committed.

use mrtk_core::coord::{ecef2pos, xyz2enu, CLIGHT};
use mrtk_core::time::Gtime;
use mrtk_io::rinex_obs::Obs;
use mrtk_nav::pppiono::PppIonoCorr;
use mrtk_ppp::iono_corr::const_iono_corr;
use mrtk_ppp::ppp::{ii, ppp_epoch, Ppp, PppOptions, NC, NX};

const RR: [f64; 3] = [-3950159.0, 3354560.0, 3700470.0];

struct Scenario {
    obs: Vec<Obs>,
    exc: Vec<bool>,
    corr: PppIonoCorr,
    x: Vec<f64>,
}

fn scenario() -> Scenario {
    let time = Gtime::gpst(2447, 454800.0);
    let sats = [1, 33, 60, 96, 106, 2, 61];
    let mut obs = Vec::new();
    let mut corr = PppIonoCorr::default();
    let mut x = vec![0.0; NX];
    for (i, &sat) in sats.iter().enumerate() {
        obs.push(Obs {
            time,
            sat,
            ..Obs::default()
        });
        let age = if i == 5 { 301 } else { 30 };
        corr.t0[(sat - 1) as usize] = time.sec - age;
        corr.dly[(sat - 1) as usize] = 1.0 + sat as f64 * 0.01 + i as f64 * 0.001;
        corr.std[(sat - 1) as usize] = if i == 1 { 1.1 } else { 0.2 + i as f64 * 0.01 };
        x[ii(sat)] = 0.7 + sat as f64 * 0.005;
    }
    let mut exc = vec![false; obs.len()];
    exc[5] = true;
    Scenario { obs, exc, corr, x }
}

fn refs(obs: &[Obs]) -> Vec<&Obs> {
    obs.iter().collect()
}

fn h_nz(rows: &mrtk_ppp::iono_corr::IonoConstraintRows, row: usize) -> Vec<usize> {
    (0..NX).filter(|&k| rows.h[k + row * NX] != 0.0).collect()
}

#[test]
fn golden_const_iono_corr_upstream_synthetic_rows() {
    let s = scenario();
    let obs = refs(&s.obs);
    let rows = const_iono_corr(&obs, Some(&s.corr), &s.exc, &RR, &s.x, &[0.0; 6], "");
    assert_eq!(rows.nv(), 4);
    assert!((rows.bsys[0] - 0.305).abs() < 1e-12);
    assert_eq!(rows.bsys[1], 0.0);
    assert!((rows.bsys[2] - 0.6065).abs() < 1e-12);
    assert!((rows.bsys[3] - 0.783).abs() < 1e-12);

    let expected = [
        (0usize, 0.0, 0.0400, ii(1)),
        (1usize, -0.0045, 0.0484, ii(60)),
        (2usize, 0.0, 0.0529, ii(96)),
        (3usize, 0.0045, 0.0676, ii(61)),
    ];
    for &(row, v, var, nz) in &expected {
        assert!(
            (rows.v[row] - v).abs() < 1e-12,
            "row{row} v {}",
            rows.v[row]
        );
        assert!(
            (rows.var[row] - var).abs() < 1e-12,
            "row{row} var {}",
            rows.var[row]
        );
        assert_eq!(h_nz(&rows, row), vec![nz], "row{row} H");
    }
}

#[test]
fn const_iono_corr_covariance_skip_and_pppopt_gates() {
    let s = scenario();
    let obs = refs(&s.obs);
    let small_cov = [0.01, 0.01, 0.01, 0.0, 0.0, 0.0];
    let rows = const_iono_corr(&obs, Some(&s.corr), &s.exc, &RR, &s.x, &small_cov, "");
    assert_eq!(
        rows.nv(),
        0,
        "converged horizontal/vertical covariance skips constraints"
    );

    let rows = const_iono_corr(
        &obs,
        Some(&s.corr),
        &s.exc,
        &RR,
        &s.x,
        &[0.0; 6],
        "-IONOCORR_COV_RATIO=2.5 -IONOCORR_REJ_STD=0.21",
    );
    assert_eq!(rows.nv(), 1, "rejstd keeps only the GPS correction");
    assert!(
        (rows.var[0] - 0.1).abs() < 1e-12,
        "covratio scales the variance"
    );
    assert_eq!(h_nz(&rows, 0), vec![ii(1)]);

    // scanf-style numeric conversion: whitespace after '=' and exponent notation
    // are accepted; tiny thresholds disable the otherwise-active small-covariance skip
    let rows = const_iono_corr(
        &obs,
        Some(&s.corr),
        &s.exc,
        &RR,
        &s.x,
        &small_cov,
        "-IONOCORR_THRE_H= 1e-3 -IONOCORR_THRE_V=1e-3",
    );
    assert_eq!(rows.nv(), 4);

    // upstream anisotropic covariance oracle: ENU horizontal variances 0.01 but
    // vertical variance 100 (and vice versa) must not skip. These ECEF covariance
    // values are the same RR-local rotations used by the temporary C probe.
    let vert_large = [
        38.3111402787025,
        27.6319082234831,
        34.0769514978144,
        -32.5261522721805,
        30.6756288888505,
        -36.1220581942052,
    ];
    let horiz_large = [
        61.6988597212975,
        72.3780917765169,
        65.9330485021856,
        32.5261522721805,
        -30.6756288888505,
        36.1220581942052,
    ];
    for cov in [vert_large, horiz_large] {
        let rows = const_iono_corr(&obs, Some(&s.corr), &s.exc, &RR, &s.x, &cov, "");
        assert_eq!(
            rows.nv(),
            4,
            "ENU-oriented covariance must control the skip gate"
        );
    }

    let rows = const_iono_corr(&obs, None, &s.exc, &RR, &s.x, &[0.0; 6], "");
    assert_eq!(rows.nv(), 0, "missing pppiono store produces no rows");
}

fn los_ecef(rr: &[f64; 3], az_deg: f64, el_deg: f64) -> [f64; 3] {
    let pos = ecef2pos(rr);
    let enu = xyz2enu(&pos);
    let (az, el) = (az_deg.to_radians(), el_deg.to_radians());
    let v_enu = [el.cos() * az.sin(), el.cos() * az.cos(), el.sin()];
    let mut out = [0.0; 3];
    for i in 0..3 {
        for j in 0..3 {
            // xyz2enu rows rotate ECEF to ENU; its transpose maps the local LOS back
            out[i] += enu[j * 3 + i] * v_enu[j];
        }
    }
    out
}

struct SyntheticRun {
    ppp: Ppp,
    ion0: [f64; 4],
    deltas: [f64; 4],
}

fn synthetic_ppp_run(ionocorr: bool) -> SyntheticRun {
    let time = Gtime::gpst(2447, 454800.0);
    let rr = RR;
    let sats = [1, 2, 3, 4];
    let ion0 = [0.8, 0.9, 1.0, 1.1];
    let deltas = [-0.8, -0.2, 0.3, 0.7];
    let f0 = 1.57542e9;
    let f1 = 1.22760e9;
    let a0 = (f0 / f0) * (f0 / f0);
    let a1 = (f0 / f1) * (f0 / f1);

    let mut obs_storage = Vec::new();
    let mut rs = Vec::new();
    for (k, &sat) in sats.iter().enumerate() {
        let az = 20.0 + k as f64 * 80.0;
        let el = 48.0 + k as f64 * 5.0;
        let e = los_ecef(&rr, az, el);
        let range = 20_200_000.0 + k as f64 * 80_000.0;
        let pos = [
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ];
        rs.push(pos);
        let geom = range;
        let ion = ion0[k];
        let p0 = geom + a0 * ion;
        let p1 = geom + a1 * ion;
        let mut o = Obs {
            time,
            sat,
            ..Obs::default()
        };
        o.p[0] = p0;
        o.p[1] = p1;
        // udbias consistency: L(m)=P(m)-2*(F1/f)^2*ion makes both initialized
        // phase biases zero, so first-epoch residuals carry no synthetic offset
        o.l[0] = (p0 - 2.0 * a0 * ion) * f0 / CLIGHT;
        o.l[1] = (p1 - 2.0 * a1 * ion) * f1 / CLIGHT;
        o.code[0] = (b'1' as u16) << 8 | b'C' as u16;
        o.code[1] = (b'2' as u16) << 8 | b'W' as u16;
        obs_storage.push(o);
    }
    let obs: Vec<&Obs> = obs_storage.iter().collect();
    let vel = vec![[0.0; 3]; obs.len()];
    let dts = vec![0.0; obs.len()];
    let var_rs = vec![0.0; obs.len()];
    let dtr = [0.0; NC];
    let mut opt = PppOptions {
        elmin: 10.0f64.to_radians(),
        ar: false,
        ionocorr,
        ..PppOptions::default()
    };
    opt.pppopt.clear();
    let mut ppp = Ppp::new(opt);
    let mut corr = PppIonoCorr::default();
    for (k, &sat) in sats.iter().enumerate() {
        corr.t0[(sat - 1) as usize] = time.sec - 20;
        corr.dly[(sat - 1) as usize] = ion0[k] + deltas[k];
        corr.std[(sat - 1) as usize] = 0.15;
    }
    let out = ppp_epoch(
        &mut ppp,
        time,
        &obs,
        &rs,
        &vel,
        &dts,
        &var_rs,
        &rr,
        &dtr,
        Some(&corr),
        None,
    );
    assert!(
        out.is_some(),
        "synthetic PPP epoch must converge ionocorr={ionocorr}"
    );
    SyntheticRun { ppp, ion0, deltas }
}

#[test]
fn ppp_prefit_consumes_iono_constraints_only_when_enabled() {
    let off = synthetic_ppp_run(false);
    let on = synthetic_ppp_run(true);
    assert!(on.ppp.prev_qr[0] > 0.0 && on.ppp.prev_qr[1] > 0.0 && on.ppp.prev_qr[2] > 0.0);
    for k in 0..4 {
        let sat = (k + 1) as i32;
        let gain = (on.ppp.x[ii(sat)] - off.ppp.x[ii(sat)]) / on.deltas[k];
        assert!(
            gain > 0.8,
            "sat{sat} constraint effect gain {gain:.3}; off={:.6} on={:.6} target_delta={:.3}",
            off.ppp.x[ii(sat)] - off.ion0[k],
            on.ppp.x[ii(sat)] - on.ion0[k],
            on.deltas[k]
        );
    }
}
