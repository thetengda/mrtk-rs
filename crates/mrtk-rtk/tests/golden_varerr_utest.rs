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
