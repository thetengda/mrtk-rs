//! golden reproduction of upstream utest_rtk_varerr.c — eratio semantics:
//! eratio[f]<=0 falls back to eratio[0] (code) or no scaling (phase);
//! code/phase ratio squared scaling.

use mrtk_rtk::rtk::{varerr_nf, RtkOptions};

const EL: f64 = std::f64::consts::FRAC_PI_4; // 45°
const NF: usize = 3;

fn var(opt: &RtkOptions, f: usize) -> f64 {
    // bl=0 dt=0 — only the a/b elevation terms live
    varerr_nf(EL, 0.0, 0.0, f, opt, NF)
}

fn opts() -> RtkOptions {
    let mut o = RtkOptions::default();
    // upstream default: eratio = {100, 100, 0}
    o.eratio = [100.0, 100.0, 0.0];
    o
}

#[test]
fn varerr_upstream_vectors() {
    let opt = opts();
    let tol = 1e-12;
    // unset eratio[2]: phase ratio 1.0, code ratio 1.0
    let r = var(&opt, 2) / var(&opt, 0);
    assert!((r - 1.0).abs() <= tol, "unset eratio[2] phase: {r}");
    let r = var(&opt, NF + 2) / var(&opt, NF);
    assert!((r - 1.0).abs() <= tol, "unset eratio[2] code: {r}");
    // eratio[1] = eratio[0]: phase ratio 1.0
    let r = var(&opt, 1) / var(&opt, 0);
    assert!((r - 1.0).abs() <= tol, "eratio[1]=eratio[0] phase: {r}");
    // L1 code/phase ratio = 100²
    let r = var(&opt, NF) / var(&opt, 0);
    assert!((r - 10000.0).abs() / 10000.0 <= tol, "L1 code/phase: {r}");

    // eratio[2] = 300: 3² scaling both phase and code
    let mut opt2 = opts();
    opt2.eratio[2] = 300.0;
    let r = var(&opt2, 2) / var(&opt2, 0);
    assert!((r - 9.0).abs() / 9.0 <= tol, "eratio[2]=300 phase: {r}");
    let r = var(&opt2, NF + 2) / var(&opt2, NF);
    assert!((r - 9.0).abs() / 9.0 <= tol, "eratio[2]=300 code: {r}");

    // negative eratio treated as unset
    let mut opt3 = opts();
    opt3.eratio[2] = -1.0;
    let r = var(&opt3, 2) / var(&opt3, 0);
    assert!((r - 1.0).abs() <= tol, "negative eratio[2] phase: {r}");
    let r = var(&opt3, NF + 2) / var(&opt3, NF);
    assert!((r - 1.0).abs() <= tol, "negative eratio[2] code: {r}");
}

#[test]
fn varerr_full_upstream_probe_vectors() {
    use mrtk_rtk::rtk::varerr_full;
    let mut opt = opts();
    // upstream b9bf varerr_probe.c, NFREQ=5/NEXOBS=5 build, printed %.17g
    let base = 5.4000000000000012e-05;
    assert_eq!(
        varerr_full(0x01, EL, 45.0, 45.0, 0.0, 0.0, 0, &opt, NF),
        base
    );
    assert_eq!(
        varerr_full(0x04, EL, 45.0, 45.0, 0.0, 0.0, 0, &opt, NF),
        0.00012150000000000004
    );
    assert_eq!(
        varerr_full(0x02, EL, 45.0, 45.0, 0.0, 0.0, 0, &opt, NF),
        0.00048600000000000016
    );
    assert_eq!(
        varerr_full(0x40, EL, 45.0, 45.0, 0.0, 0.0, 0, &opt, NF),
        0.00012150000000000004
    );

    opt.err[5] = 45.0;
    opt.err[6] = 0.001;
    assert_eq!(
        varerr_full(0x01, EL, 45.0, 45.0, 0.0, 0.0, 0, &opt, NF),
        5.6000000000000013e-05
    );
    assert_eq!(
        varerr_full(0x01, EL, 35.0, 45.0, 0.0, 0.0, 0, &opt, NF),
        6.5000000000000008e-05
    );
    assert_eq!(
        varerr_full(0x01, EL, 35.0, 25.0, 0.0, 0.0, 0, &opt, NF),
        0.000164
    );
    assert_eq!(
        varerr_full(0x01, EL, 50.0, 48.0, 0.0, 0.0, 0, &opt, NF),
        5.6000000000000013e-05
    );

    opt.ionoopt = 3; // upstream IONOOPT_IFLC
    assert_eq!(
        varerr_full(0x01, EL, 35.0, 25.0, 0.0, 0.0, 0, &opt, NF),
        0.0014760000000000001
    );
    assert_eq!(
        varerr_full(0x04, EL, 35.0, 25.0, 0.0, 0.0, 0, &opt, NF),
        0.0033210000000000002
    );
}

fn ddres_first_phase_variance(snr2_rover: f64, snr2_base: f64, halfc: bool) -> f64 {
    use mrtk_io::rinex_obs::Obs;
    use mrtk_rtk::rtk::{ddres_x, ib, Rtk, NFREQ as RTKNF, NX};
    let mut opt = opts();
    opt.err[5] = 45.0;
    opt.err[6] = 0.001;
    let pos = [-3961904.0, 3348994.0, 3698211.0];
    let mut rtk = Rtk::new(pos, opt);
    let ns = 3;
    let sat = [1i32, 2, 3];
    let iu = [0usize, 1, 2];
    let ir = [0usize, 1, 2];
    let el = [80.0f64, 50.0, 40.0];
    let mut y = vec![0.0f64; ns * 2 * RTKNF * 2];
    let mut e = vec![0.0f64; ns * 2 * 3];
    let mut azel = vec![0.0f64; ns * 2 * 2];
    let freq = vec![1.57542e9f64; ns * 2 * RTKNF];
    for i in 0..ns {
        rtk.ssat[sat[i] as usize - 1].sys = 1;
        for r in 0..2 {
            let o = i + r * ns;
            y[o * RTKNF * 2] = 1.0;
            y[RTKNF + o * RTKNF * 2] = 1.0;
            azel[1 + o * 2] = el[i].to_radians();
            e[2 + o * 3] = 1.0;
        }
    }
    let mut x = vec![0.0f64; NX];
    x[0] = pos[0] + 10.0;
    x[1] = pos[1] + 10.0;
    x[2] = pos[2] + 10.0;
    let mut p = vec![0.0f64; NX * NX];
    for &s in &sat {
        let b = ib(s, 0);
        p[b + b * NX] = 1.0;
    }
    let make_side = |base: bool| -> Vec<Obs> {
        sat.iter()
            .enumerate()
            .map(|(i, &s)| {
                let mut o = Obs {
                    sat: s,
                    ..Default::default()
                };
                o.snr[0] = if s == 2 {
                    if base {
                        snr2_base
                    } else {
                        snr2_rover
                    }
                } else {
                    45.0
                };
                if halfc && s == 2 && !base {
                    o.lli[0] = 0x02; // upstream LLI_HALFC
                }
                let _ = i;
                o
            })
            .collect()
    };
    let rover_vec = make_side(false);
    let base_vec = make_side(true);
    let rover: Vec<&Obs> = rover_vec.iter().collect();
    let base: Vec<&Obs> = base_vec.iter().collect();
    let (_v, _h, r, _nv, _nb, _vflg) = ddres_x(
        &mut rtk,
        &rover,
        &base,
        0.0,
        &x,
        Some(&p),
        &y,
        &e,
        &azel,
        &freq,
        &sat,
        &iu,
        &ir,
        ns,
    );
    r[0]
}

#[test]
fn ddres_consumes_snr_and_halfcycle_variance_terms() {
    use mrtk_rtk::rtk::varerr_full;
    let opt = {
        let mut o = opts();
        o.err[5] = 45.0;
        o.err[6] = 0.001;
        o
    };
    let reference = varerr_full(
        0x01,
        80.0f64.to_radians(),
        45.0,
        45.0,
        10.0,
        0.0,
        0,
        &opt,
        NF,
    );
    let second = varerr_full(
        0x01,
        50.0f64.to_radians(),
        35.0,
        25.0,
        10.0,
        0.0,
        0,
        &opt,
        NF,
    );
    let got = ddres_first_phase_variance(35.0, 25.0, false);
    assert_eq!(
        got,
        reference + second,
        "ddres must consume rover/base C/N0"
    );
    let got_half = ddres_first_phase_variance(35.0, 25.0, true);
    assert_eq!(
        got_half,
        reference + (second + 0.01),
        "half-cycle rover phase adds 0.01"
    );
}
