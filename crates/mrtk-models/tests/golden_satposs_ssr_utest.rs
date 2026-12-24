//! golden: upstream satposs transmission-time orchestration for SSR ephemerides.
//! Numeric rows are direct libmrtklib synthetic-probe output with the same
//! compile definitions as the reference binary.

use mrtk_core::time::Gtime;
use mrtk_models::ssrpos::{satposs_ssr, SsrReference};
use mrtk_nav::eph::{Eph, Geph, Nav};
use mrtk_nav::has::Ssr;

fn fill_nav() -> (Nav, Gtime, Gtime) {
    let toe = Gtime::gpst(2447, 454800.0);
    let time = toe.timeadd(100.0);
    let mut nav = Nav::default();
    nav.eph.push(Eph {
        sat: 1,
        iode: 7,
        iodc: 7,
        week: 2447,
        toe,
        toc: toe,
        ttr: toe,
        a: 26560000.0,
        e: 0.01,
        i0: 55.0f64.to_radians(),
        omg0: 20.0f64.to_radians(),
        omg: 30.0f64.to_radians(),
        m0: 10.0f64.to_radians(),
        deln: 0.0001,
        omgd: -8.0e-9,
        idot: 1.0e-10,
        crc: 120.0,
        crs: 30.0,
        cuc: 2.0e-6,
        cus: 3.0e-6,
        cic: 1.0e-7,
        cis: 2.0e-7,
        toes: 454800.0,
        fit: 4.0,
        f0: 1.0e-5,
        f1: 2.0e-12,
        f2: -3.0e-18,
        ..Eph::default()
    });
    (nav, toe, time)
}

fn fill_ssr(time: Gtime) -> Vec<Ssr> {
    let mut ssr = vec![Ssr::default(); 231];
    let s = &mut ssr[0];
    s.t0[0] = time.timeadd(-20.0);
    s.t0[1] = time.timeadd(-10.0);
    s.t0[2] = time.timeadd(-1.0);
    s.udi[0] = 30.0;
    s.udi[1] = 2.0;
    s.udi[2] = 1.0;
    s.iod[0] = 4;
    s.iod[1] = 4;
    s.iod[2] = 4;
    s.iode = 7;
    s.ura = 0;
    s.deph = [1.0, 2.0, 3.0];
    s.ddeph = [0.01, -0.02, 0.03];
    s.dclk = [10.0, 0.1, 0.001];
    s.hrclk = 0.5;
    ssr
}

fn assert_close(got: f64, want: f64, tol: f64, label: &str) {
    assert!(
        (got - want).abs() <= tol,
        "{label}: got {got:.15e}, want {want:.15e}"
    );
}

#[test]
fn golden_satposs_ssr_upstream_transmission_time_chain() {
    let (nav, _toe, time) = fill_nav();
    let ssr = fill_ssr(time);
    let p = [22222222.0, 0.0, 0.0, 0.0, 0.0];
    let out = satposs_ssr(
        time,
        time,
        1,
        &p,
        &nav,
        &ssr[0],
        SsrReference::Apc,
        None,
        None,
    );
    assert!(out.ok && out.svh == 0);
    let oracle_rs = [
        13096539.443507073447,
        -17755996.431896813214,
        14313786.106849573553,
        785.300401970744,
        3819.963213056326,
        4044.172056019306,
    ];
    for i in 0..3 {
        assert_close(out.rs[i], oracle_rs[i], 2e-8, "position");
    }
    for i in 3..6 {
        assert_close(out.rs[i], oracle_rs[i], 2e-9, "velocity");
    }
    assert_close(out.dts[0], 1.00307923389144e-05, 1e-15, "clock");
    assert_close(out.dts[1], 1.99940044481212e-12, 1e-16, "clock drift");
    assert_close(out.var, 0.0225, 1e-15, "variance");
}

#[test]
fn satposs_ssr_no_pseudorange_or_broadcast_clock_is_empty() {
    let (nav, _toe, time) = fill_nav();
    let ssr = fill_ssr(time);
    let zero = [0.0; 5];
    let out = satposs_ssr(
        time,
        time,
        1,
        &zero,
        &nav,
        &ssr[0],
        SsrReference::Apc,
        None,
        None,
    );
    assert!(!out.ok);

    let nav_empty = Nav::default();
    let p = [22222222.0, 0.0, 0.0, 0.0, 0.0];
    let out = satposs_ssr(
        time,
        time,
        1,
        &p,
        &nav_empty,
        &ssr[0],
        SsrReference::Apc,
        None,
        None,
    );
    assert!(!out.ok);
}

#[test]
fn golden_satposs_ssr_glo_upstream_clock_and_position_chain() {
    let time = Gtime::gpst(2447, 454900.0);
    let sat = 33;
    let mut nav = Nav::default();
    nav.geph.push(Geph {
        sat,
        iode: 7,
        frq: 0,
        svh: 0,
        toe: time,
        tof: time,
        pos: [13000000.0, -17000000.0, 14000000.0],
        vel: [700.0, 3800.0, 4000.0],
        taun: -1.0e-5,
        gamn: 2.0e-12,
        ..Geph::default()
    });
    let mut corr = Ssr::default();
    corr.t0[0] = time.timeadd(-20.0);
    corr.t0[1] = time.timeadd(-10.0);
    corr.t0[2] = time.timeadd(-1.0);
    corr.udi[0] = 30.0;
    corr.udi[1] = 2.0;
    corr.udi[2] = 1.0;
    corr.iod[0] = 4;
    corr.iod[1] = 4;
    corr.iod[2] = 4;
    corr.iode = 7;
    corr.deph = [1.0, 2.0, 3.0];
    corr.ddeph = [0.01, -0.02, 0.03];
    corr.dclk = [10.0, 0.1, 0.001];
    corr.hrclk = 0.5;
    let p = [22222222.0, 0.0, 0.0, 0.0, 0.0];
    let out = satposs_ssr(
        time,
        time,
        sat,
        &p,
        &nav,
        &corr,
        SsrReference::Apc,
        None,
        None,
    );
    assert!(out.ok && out.svh == 0);
    let oracle_rs = [
        12999950.016315137967,
        -17000281.378960814327,
        13999700.161592360586,
        699.976913630962,
        3799.984343349934,
        4000.024572014809,
    ];
    for i in 0..3 {
        assert_close(out.rs[i], oracle_rs[i], 2e-8, "glo position");
    }
    for i in 3..6 {
        assert_close(out.rs[i], oracle_rs[i], 2e-9, "glo velocity");
    }
    assert_close(out.dts[0], 1.00382671837391e-05, 1e-15, "glo clock");
    assert_close(out.dts[1], 1.9999989484638e-12, 1e-16, "glo drift");
    assert_close(out.var, 0.0225, 1e-15, "glo variance");

    nav.geph[0].taun = 2.0;
    let out = satposs_ssr(
        time,
        time,
        sat,
        &p,
        &nav,
        &corr,
        SsrReference::Apc,
        None,
        None,
    );
    assert!(!out.ok, "upstream rejects corrupted GLO clock data");
}
