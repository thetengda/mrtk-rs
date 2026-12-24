//! golden: upstream MADOCA corr_meas SSR bias selection/drop semantics.
//! Numeric signs and gates are from the temporary direct C probe that includes
//! upstream src/pos/mrtk_ppp.c; the probe itself is not committed. Key oracle
//! rows: valid GPS L1C/L2X ret1 with P0=22222222.123000003397 (0.123f32
//! quantization), L0=21143741.355296801776; zero-bias invalid-flags and
//! invalid sentinels ret0/zero measurements; L5Q fallback ret1; GLONASS
//! missing phase-bias ret1 with raw carrier and corrected pseudorange; GPS
//! missing L2 phase-bias leaves L1/P1/P2 corrected but ret0 because Lc/Pc
//! cannot be formed.

use mrtk_core::coord::CLIGHT;
use mrtk_core::time::Gtime;
use mrtk_io::rinex_obs::Obs;
use mrtk_nav::has::Ssr;
use mrtk_nav::mcssr::mcssr_sel_biascode;
use mrtk_nav::satpos::NavSys;
use mrtk_ppp::ppp::{ib, ii, it, ppp_epoch, Ppp, PppOptions, NC};
use mrtk_ppp::ssr_meas::{corr_meas_madoca, packed_obs_code, CORR_QZS_MADOCA};

const CODE_L1C: u8 = 1;
const CODE_L1X: u8 = 12;
const CODE_L2C: u8 = 14;
const CODE_L2X: u8 = 18;
const CODE_L5Q: u8 = 25;
const CODE_L5X: u8 = 26;

fn ssr_with_l1_l2() -> Ssr {
    let mut s = Ssr::default();
    for (code, cb, pb) in [(CODE_L1C, 0.123f32, -0.0456), (CODE_L2X, 0.234f32, -0.0567)] {
        let k = (code - 1) as usize;
        s.cbias[k] = cb;
        s.pbias[k] = pb;
        s.vcbias[k] = 1;
        s.vpbias[k] = 1;
    }
    s
}

#[test]
fn mcssr_biascode_selection_matches_upstream_table() {
    assert_eq!(mcssr_sel_biascode(NavSys::Gps, 2), 3, "GPS L1P -> L1W");
    assert_eq!(mcssr_sel_biascode(NavSys::Gps, 18), CODE_L2X, "GPS L2X");
    assert_eq!(mcssr_sel_biascode(NavSys::Gps, 19), 20, "GPS L2P -> L2W");
    assert_eq!(
        mcssr_sel_biascode(NavSys::Glo, 2),
        CODE_L1C,
        "GLO L1P -> G1C group"
    );
    assert_eq!(
        mcssr_sel_biascode(NavSys::Gal, 11),
        CODE_L1X,
        "GAL E1B -> E1B+C"
    );
    assert_eq!(
        mcssr_sel_biascode(NavSys::Gal, 33),
        31,
        "GAL E6X -> E6B+C code L6B"
    );
    assert_eq!(
        mcssr_sel_biascode(NavSys::Qzs, 8),
        CODE_L1X,
        "QZS L1L -> L1X"
    );
    assert_eq!(mcssr_sel_biascode(NavSys::Qzs, 9), 9, "QZS L1E stays L1E");
    assert_eq!(mcssr_sel_biascode(NavSys::Cmp, 41), 40, "BDS B1Q -> B1I");
    assert_eq!(mcssr_sel_biascode(NavSys::Cmp, 61), 61, "BDS L7D stays B2b");
    assert_eq!(mcssr_sel_biascode(NavSys::Sbs, 1), 0);
}

#[test]
fn golden_corr_meas_madoca_bias_sign_validity_and_drop() {
    let ssr = ssr_with_l1_l2();
    let raw_l = 100.0;
    let raw_p = 200.0;
    let out = corr_meas_madoca(&ssr, NavSys::Gps, CODE_L1C, raw_l, raw_p);
    assert!(out.l.is_some() && out.p.is_some());
    assert!((out.l.unwrap() - (raw_l - 0.0456)).abs() < 1e-12);
    assert!((out.p.unwrap() - (raw_p + f64::from(0.123f32))).abs() < 1e-12);
    assert_eq!(out.ssrcode, CODE_L1C);

    let mut nonzero_invalid = ssr_with_l1_l2();
    nonzero_invalid.vcbias[(CODE_L1C - 1) as usize] = 0;
    nonzero_invalid.vpbias[(CODE_L1C - 1) as usize] = 0;
    let out = corr_meas_madoca(&nonzero_invalid, NavSys::Gps, CODE_L1C, raw_l, raw_p);
    assert!(
        out.l.is_some() && out.p.is_some(),
        "upstream applies a nonzero stored bias even when its valid flag is clear"
    );
    assert!((out.l.unwrap() - (raw_l - 0.0456)).abs() < 1e-12);
    assert!((out.p.unwrap() - (raw_p + f64::from(0.123f32))).abs() < 1e-12);

    let mut zero_invalid = Ssr::default();
    zero_invalid.vcbias[(CODE_L1C - 1) as usize] = 0;
    zero_invalid.vpbias[(CODE_L1C - 1) as usize] = 0;
    let out = corr_meas_madoca(&zero_invalid, NavSys::Gps, CODE_L1C, raw_l, raw_p);
    assert!(
        out.l.is_none() && out.p.is_none(),
        "zero bias without valid flags drops both measurements"
    );

    let mut zero_valid = Ssr::default();
    zero_valid.vcbias[(CODE_L1C - 1) as usize] = 1;
    zero_valid.vpbias[(CODE_L1C - 1) as usize] = 1;
    let out = corr_meas_madoca(&zero_valid, NavSys::Gps, CODE_L1C, raw_l, raw_p);
    assert_eq!(out.l, Some(raw_l));
    assert_eq!(out.p, Some(raw_p));

    let mut invalid = ssr_with_l1_l2();
    invalid.cbias[(CODE_L1C - 1) as usize] = -81.92;
    invalid.pbias[(CODE_L1C - 1) as usize] = -52.4288;
    let out = corr_meas_madoca(&invalid, NavSys::Gps, CODE_L1C, raw_l, raw_p);
    assert!(
        out.l.is_none() && out.p.is_none(),
        "SSR invalid sentinels drop measurements"
    );
}

#[test]
fn corr_meas_madoca_l5q_fallback_and_glo_missing_phase() {
    let mut ssr = Ssr::default();
    let k = (CODE_L5X - 1) as usize;
    ssr.cbias[k] = 0.321;
    ssr.pbias[k] = -0.0654;
    ssr.vcbias[k] = 1;
    ssr.vpbias[k] = 1;
    let out = corr_meas_madoca(&ssr, NavSys::Gps, CODE_L5Q, 100.0, 200.0);
    assert_eq!(
        out.ssrcode, CODE_L5X,
        "IS-QZSS-MDC-003 backward-compatible L5Q fallback"
    );
    assert!((out.p.unwrap() - (200.0 + f64::from(0.321f32))).abs() < 1e-12);
    assert!((out.l.unwrap() - 99.9346).abs() < 1e-12);

    let mut glo = Ssr::default();
    let k = (CODE_L1C - 1) as usize;
    glo.cbias[k] = 0.4;
    glo.vcbias[k] = 1;
    let out = corr_meas_madoca(&glo, NavSys::Glo, CODE_L1C, 100.0, 200.0);
    assert_eq!(
        out.l,
        Some(100.0),
        "GLONASS keeps carrier without a phase bias"
    );
    assert!((out.p.unwrap() - (200.0 + f64::from(0.4f32))).abs() < 1e-12);

    let out = corr_meas_madoca(&ssr, NavSys::Gps, CODE_L2C, 100.0, 200.0);
    assert!(
        out.l.is_none() && out.p.is_none(),
        "unmapped observation code drops both measurements"
    );
}

fn los_ecef(rr: &[f64; 3], az_deg: f64, el_deg: f64) -> [f64; 3] {
    let pos = mrtk_core::coord::ecef2pos(rr);
    let enu = mrtk_core::coord::xyz2enu(&pos);
    let (az, el) = (az_deg.to_radians(), el_deg.to_radians());
    let v_enu = [el.cos() * az.sin(), el.cos() * az.cos(), el.sin()];
    let mut out = [0.0; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i] += enu[j * 3 + i] * v_enu[j];
        }
    }
    out
}

fn synthetic_madoca_epoch(
    with_bias: bool,
    correction: i32,
    valid_l2_phase_bias: bool,
) -> Option<(([f64; 3], u8), Ppp)> {
    let time = Gtime::gpst(2447, 454800.0);
    let rr = [-3950159.0, 3354560.0, 3700470.0];
    let sats = [1, 2, 3, 4];
    let f0 = 1.57542e9;
    let f1 = 1.22760e9;
    let a0 = 1.0;
    let a1 = (f0 / f1) * (f0 / f1);
    let ion0 = [0.8, 0.9, 1.0, 1.1];
    let cbias = [0.2, -0.1, 0.15, -0.2];
    let pbias = [0.03, -0.02, 0.01, -0.04];

    let mut obs_storage = Vec::new();
    let mut rs = Vec::new();
    let mut table = vec![Ssr::default(); 221];
    for (k, &sat) in sats.iter().enumerate() {
        let e = los_ecef(&rr, 20.0 + k as f64 * 80.0, 48.0 + k as f64 * 5.0);
        let range = 20_200_000.0 + k as f64 * 80_000.0;
        rs.push([
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ]);
        let ion = ion0[k];
        let cb = if with_bias { cbias[k] } else { 0.0 };
        let pb = if with_bias { pbias[k] } else { 0.0 };
        // generate receiver measurements so corr_meas removes the injected biases:
        // upstream applies P+=cbias and L+=pbias
        let p0 = range + a0 * ion - cb;
        let p1 = range + a1 * ion - cb;
        let mut o = Obs {
            time,
            sat,
            ..Obs::default()
        };
        o.p[0] = p0;
        o.p[1] = p1;
        o.l[0] = (range - a0 * ion - pb) * f0 / CLIGHT;
        o.l[1] = (range - a1 * ion - pb) * f1 / CLIGHT;
        o.code[0] = (b'1' as u16) << 8 | b'C' as u16;
        o.code[1] = (b'2' as u16) << 8 | b'X' as u16;
        obs_storage.push(o);

        let rec = &mut table[(sat - 1) as usize];
        for (code, cbv, pbv) in [
            (CODE_L1C, cbias[k], pbias[k]),
            (CODE_L2X, cbias[k], pbias[k]),
        ] {
            let q = (code - 1) as usize;
            rec.cbias[q] = cbv as f32;
            rec.pbias[q] = pbv;
            rec.vcbias[q] = 1;
            rec.vpbias[q] = 1;
        }
        if !valid_l2_phase_bias {
            let q = (CODE_L2X - 1) as usize;
            rec.pbias[q] = 0.0;
            rec.vpbias[q] = 0;
        }
    }
    let obs: Vec<&Obs> = obs_storage.iter().collect();
    let vel = vec![[0.0; 3]; obs.len()];
    let dts = vec![0.0; obs.len()];
    let var_rs = vec![0.0; obs.len()];
    let dtr = [0.0; NC];
    let mut opt = PppOptions {
        elmin: 10.0f64.to_radians(),
        ar: false,
        correction,
        ..PppOptions::default()
    };
    opt.pppopt.clear();
    let mut ppp = Ppp::new(opt);
    let table_opt = Some(&table[..]);
    let out = ppp_epoch(
        &mut ppp, time, &obs, &rs, &vel, &dts, &var_rs, &rr, &dtr, None, table_opt,
    )?;
    Some((out, ppp))
}

fn process_noise_interval_case(dt: f64) -> Ppp {
    let time0 = Gtime::gpst(2447, 454800.0);
    let rr = [-3950159.0, 3354560.0, 3700470.0];
    let sats = [1, 2, 3, 4];
    let f0 = 1.57542e9;
    let f1 = 1.22760e9;
    let ion0 = [0.8, 0.9, 1.0, 1.1];
    let cbias = [0.2, -0.1, 0.15, -0.2];
    let pbias = [0.03, -0.02, 0.01, -0.04];
    let a0 = 1.0;
    let a1 = (f0 / f1) * (f0 / f1);
    let mut obs_storage = Vec::new();
    let mut rs = Vec::new();
    let mut table = vec![Ssr::default(); 221];
    for (k, &sat) in sats.iter().enumerate() {
        let e = los_ecef(&rr, 20.0 + k as f64 * 80.0, 48.0 + k as f64 * 5.0);
        let range = 20_200_000.0 + k as f64 * 80_000.0;
        rs.push([
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ]);
        let ion = ion0[k];
        let cb = cbias[k];
        let pb = pbias[k];
        let mut o = Obs {
            time: time0,
            sat,
            ..Obs::default()
        };
        o.p[0] = range + a0 * ion - cb;
        o.p[1] = range + a1 * ion - cb;
        o.l[0] = (range - a0 * ion - pb) * f0 / CLIGHT;
        o.l[1] = (range - a1 * ion - pb) * f1 / CLIGHT;
        o.code[0] = (b'1' as u16) << 8 | b'C' as u16;
        o.code[1] = (b'2' as u16) << 8 | b'X' as u16;
        obs_storage.push(o);
        let rec = &mut table[(sat - 1) as usize];
        for (code, cbv, pbv) in [
            (CODE_L1C, cbias[k], pbias[k]),
            (CODE_L2X, cbias[k], pbias[k]),
        ] {
            let q = (code - 1) as usize;
            rec.cbias[q] = cbv as f32;
            rec.pbias[q] = pbv;
            rec.vcbias[q] = 1;
            rec.vpbias[q] = 1;
        }
    }
    let vel = vec![[0.0; 3]; obs_storage.len()];
    let dts = vec![0.0; obs_storage.len()];
    let var_rs = vec![0.0; obs_storage.len()];
    let dtr = [0.0; NC];
    let mut opt = PppOptions {
        elmin: 10.0f64.to_radians(),
        ar: false,
        correction: CORR_QZS_MADOCA,
        ..PppOptions::default()
    };
    opt.pppopt.clear();
    /* amplify the configured upstream random walks so the ordering regression
    is observable after the measurement update rather than only in hidden
    pre-update covariance */
    opt.prn[1] = 1.0;
    opt.prn[2] = 1.0;
    let mut ppp = Ppp::new(opt);
    let obs0: Vec<&Obs> = obs_storage.iter().collect();
    assert!(
        ppp_epoch(
            &mut ppp,
            time0,
            &obs0,
            &rs,
            &vel,
            &dts,
            &var_rs,
            &rr,
            &dtr,
            None,
            Some(&table)
        )
        .is_some(),
        "first synthetic epoch solvable"
    );
    let time1 = time0.timeadd(dt);
    /* keep the trop state in the random-walk branch: the bias-free synthetic
    measurements can drive the true-zero ZTD exactly to zero, in which case
    upstream reinitialization (not process noise) is correctly taken instead */
    ppp.x[it()] = 0.5;
    for o in &mut obs_storage {
        o.time = time1;
    }
    let obs1: Vec<&Obs> = obs_storage.iter().collect();
    assert!(
        ppp_epoch(
            &mut ppp,
            time1,
            &obs1,
            &rs,
            &vel,
            &dts,
            &var_rs,
            &rr,
            &dtr,
            None,
            Some(&table)
        )
        .is_some(),
        "second synthetic epoch solvable dt={dt}"
    );
    ppp
}

#[test]
fn ppp_epoch_applies_process_noise_using_current_interval_before_temporal_updates() {
    /* Upstream rtkpos computes rtk->tt immediately after the SPP seed and
    before pppos. If tt is instead assigned at the end of ppp_epoch, the
    second epoch is indistinguishable from dt=0 because no tropo/iono process
    noise has been added yet. Compare otherwise identical deterministic runs. */
    let zero = process_noise_interval_case(0.0);
    let one = process_noise_interval_case(1.0);
    let zt = it() + it() * mrtk_ppp::ppp::NX;
    assert!(
        one.p[zt] > zero.p[zt] + 1e-12,
        "trop covariance dt1={:.15e} dt0={:.15e}",
        one.p[zt],
        zero.p[zt]
    );
    for sat in 1..=4 {
        let z = ii(sat) + ii(sat) * mrtk_ppp::ppp::NX;
        assert!(
            one.p[z] > zero.p[z] + 1e-12,
            "sat{sat} iono covariance dt1={:.15e} dt0={:.15e}",
            one.p[z],
            zero.p[z]
        );
    }
}

#[test]
fn ppp_epoch_consumes_madoca_ssr_bias_and_empty_store_drops_measurements() {
    assert_eq!(packed_obs_code((b'1' as u16) << 8 | b'C' as u16), CODE_L1C);
    assert_eq!(packed_obs_code((b'2' as u16) << 8 | b'X' as u16), CODE_L2X);

    let corrected = synthetic_madoca_epoch(true, CORR_QZS_MADOCA, true)
        .expect("valid SSR biases keep the synthetic PPP epoch solvable");
    let reference = synthetic_madoca_epoch(false, mrtk_ppp::ssr_meas::CORR_IGS, true)
        .expect("unbiased reference epoch is solvable");
    for k in 0..4 {
        let sat = k as i32 + 1;
        let dion = corrected.1.x[mrtk_ppp::ppp::ii(sat)] - reference.1.x[mrtk_ppp::ppp::ii(sat)];
        assert!(
            dion.abs() < 1e-8,
            "sat{sat} corrected/reference iono delta {dion:.3e}"
        );
        for f in 0..2 {
            let dbias = corrected.1.x[ib(sat, f)] - reference.1.x[ib(sat, f)];
            assert!(
                dbias.abs() < 1e-8,
                "sat{sat} f{f} corrected/reference ambiguity delta {dbias:.3e}"
            );
        }
    }
    let dpos = (0..3)
        .map(|i| corrected.0 .0[i] - reference.0 .0[i])
        .fold(0.0f64, |a, d| a.max(d.abs()));
    assert!(dpos < 1e-8, "corrected/reference position delta {dpos:.3e}");

    let missing_l2_phase = synthetic_madoca_epoch(true, CORR_QZS_MADOCA, false);
    assert!(
        missing_l2_phase.is_none(),
        "upstream corr_meas returns no-sufficient-data for the whole satellite when the first iono-free pair is incomplete"
    );

    let time = Gtime::gpst(2447, 454800.0);
    let rr = [-3950159.0, 3354560.0, 3700470.0];
    let mut obs_storage = Vec::new();
    let mut rs = Vec::new();
    for k in 0..4 {
        let e = los_ecef(&rr, 20.0 + k as f64 * 80.0, 48.0 + k as f64 * 5.0);
        let range = 20_200_000.0 + k as f64 * 80_000.0;
        rs.push([
            rr[0] + range * e[0],
            rr[1] + range * e[1],
            rr[2] + range * e[2],
        ]);
        let mut o = Obs {
            time,
            sat: k as i32 + 1,
            ..Obs::default()
        };
        o.p[0] = range;
        o.p[1] = range;
        o.l[0] = range * 1.57542e9 / CLIGHT;
        o.l[1] = range * 1.22760e9 / CLIGHT;
        o.code[0] = (b'1' as u16) << 8 | b'C' as u16;
        o.code[1] = (b'2' as u16) << 8 | b'X' as u16;
        obs_storage.push(o);
    }
    let obs: Vec<&Obs> = obs_storage.iter().collect();
    let empty = vec![Ssr::default(); 221];
    let vel = vec![[0.0; 3]; obs.len()];
    let dts = vec![0.0; obs.len()];
    let var_rs = vec![0.0; obs.len()];
    let dtr = [0.0; NC];
    let mut ppp = Ppp::new(PppOptions {
        elmin: 10.0f64.to_radians(),
        ar: false,
        correction: CORR_QZS_MADOCA,
        ..PppOptions::default()
    });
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
        None,
        Some(&empty),
    );
    assert!(
        out.is_none(),
        "empty MADOCA SSR store drops every measurement upstream-style"
    );
}

#[test]
fn ppp_frequency_comes_from_observed_code_and_signal_plan() {
    use mrtk_io::sigplan::{set_obsdef, SigPlan, SYS_GPS};
    use mrtk_ppp::ppp::freq_of_obs;

    let pack = |s: &str| {
        let b = s.as_bytes();
        (b[0] as u16) << 8 | b[1] as u16
    };
    let mut o = Obs::default();
    o.sat = 1;
    o.code[0] = pack("1C");
    o.code[1] = pack("5X");
    let mut opt = PppOptions::default();
    let ppp = Ppp::new(opt.clone());
    let f = freq_of_obs(&ppp, NavSys::Gps, 1, &o, 1);
    assert!(
        (f - 1.17645e9).abs() < 1.0,
        "upstream sat2freq uses the observed L5X code, not slot-1 nominal L2: {f}"
    );

    let mut plan = SigPlan::default_layout();
    set_obsdef(&mut plan, SYS_GPS, &[1, 2, 0, 0, 0, 0, 0]);
    opt.sigplan = plan;
    let ppp = Ppp::new(opt);
    assert_eq!(
        freq_of_obs(&ppp, NavSys::Gps, 1, &o, 1),
        0.0,
        "a band outside the configured signal plan has no frequency upstream"
    );
}

#[test]
fn glo_frequency_requires_upstream_shifted_fdma_channel() {
    use mrtk_io::sig::satno;
    use mrtk_ppp::ppp::freq_of_obs;

    let pack = |s: &str| {
        let b = s.as_bytes();
        (b[0] as u16) << 8 | b[1] as u16
    };
    let sat = satno(NavSys::Glo, 1);
    assert_eq!(sat, 33);
    let mut o = Obs::default();
    o.sat = sat;
    o.code[0] = pack("1C");
    let mut ppp = Ppp::new(PppOptions::default());
    assert_eq!(
        freq_of_obs(&ppp, NavSys::Glo, sat, &o, 0),
        0.0,
        "upstream oracle glo_l1c_unknown=0.000: channel zero must not silently mean nominal FDMA channel zero"
    );
    ppp.glo_fcn[(sat - 1) as usize] = 8;
    assert!(
        (freq_of_obs(&ppp, NavSys::Glo, sat, &o, 0) - 1.602e9).abs() < 1.0,
        "upstream oracle glo_l1c_fcn0=1602000000.000"
    );
    ppp.glo_fcn[(sat - 1) as usize] = 9;
    assert!(
        (freq_of_obs(&ppp, NavSys::Glo, sat, &o, 0) - 1.6025625e9).abs() < 1.0,
        "upstream oracle glo_l1c_fcn1=1602562500.000"
    );
}
