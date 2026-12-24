//! golden: upstream generic satpos_ssr synthetic direct-probe oracle.
//! The temporary C probe calls upstream satpos(..., EPHOPT_SSRAPC/SSRCOM) with
//! the compile definitions used by libmrtklib; numeric outputs below are that
//! oracle. The probe itself is not committed.

use mrtk_core::time::Gtime;
use mrtk_models::antenna::Pcv;
use mrtk_models::ssrpos::{satpos_ssr, SsrReference};
use mrtk_nav::eph::{Eph, Nav};
use mrtk_nav::has::Ssr;

fn fill_nav() -> (Nav, Gtime, Gtime) {
    let toe = Gtime::gpst(2447, 454800.0);
    let time = toe.timeadd(100.0);
    let mut nav = Nav::default();
    nav.eph.push(Eph {
        sat: 1,
        type_: 0,
        iode: 7,
        iodc: 7,
        sva: 0,
        svh: 0,
        week: 2447,
        toe,
        toc: toe,
        ttr: toe,
        a: 26_560_000.0,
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

fn fill_ssr(time: Gtime) -> Ssr {
    let mut s = Ssr::default();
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
    s
}

fn pcv() -> Pcv {
    let mut p = Pcv::default();
    p.off[0] = [0.1, 0.2, 1.0];
    p.off[1] = [0.3, -0.1, 1.5];
    p
}

fn assert_close(got: f64, oracle: f64, tol: f64, label: &str) {
    assert!(
        (got - oracle).abs() <= tol,
        "{label}: got {got:.15e}, oracle {oracle:.15e}, diff {:.3e}",
        got - oracle
    );
}

#[test]
fn golden_satpos_ssr_apc_com_upstream_synthetic() {
    let (nav, _toe, time) = fill_nav();
    let ssr = fill_ssr(time);
    let pcv = pcv();

    let apc = satpos_ssr(time, time, 1, &nav, &ssr, SsrReference::Apc, None, None);
    assert!(apc.ok && apc.svh == 0);
    let oracle_rs = [
        13096597.663255386055,
        -17755713.233056046069,
        14314085.920257922262,
        785.286299884319,
        3820.029582828283,
        4044.105986133218,
    ];
    for i in 0..6 {
        assert_close(
            apc.rs[i],
            oracle_rs[i],
            if i < 3 { 2e-8 } else { 2e-9 },
            "apc rs",
        );
    }
    assert_close(apc.dts[0], 1.00308209555906e-5, 2e-15, "apc dts");
    assert_close(apc.dts[1], 1.9994e-12, 1e-16, "apc drift");
    assert_close(apc.var, 0.0225, 1e-15, "apc var");

    let com = satpos_ssr(
        time,
        time,
        1,
        &nav,
        &ssr,
        SsrReference::Com,
        Some(&pcv),
        None,
    );
    assert!(com.ok && com.svh == 0);
    let oracle_com = [
        13096597.638394046575,
        -17755713.472318366170,
        14314085.228889597580,
    ];
    for i in 0..3 {
        assert_close(com.rs[i], oracle_com[i], 2e-8, "com rs");
    }
    assert_close(com.dts[0], 1.00308209555906e-5, 2e-15, "com dts");
    assert_close(com.var, 0.0225, 1e-15, "com var");
}

#[test]
fn satpos_ssr_upstream_age_iod_and_size_gates() {
    let (nav, _toe, time) = fill_nav();
    let mut ssr = fill_ssr(time);

    ssr.iod[1] = 5;
    let out = satpos_ssr(time, time, 1, &nav, &ssr, SsrReference::Apc, None, None);
    assert!(!out.ok && out.svh == -1, "orbit/clock iod inconsistency");

    let mut ssr = fill_ssr(time);
    ssr.t0[0] = time.timeadd(-61.0);
    let out = satpos_ssr(time, time, 1, &nav, &ssr, SsrReference::Apc, None, None);
    assert!(
        !out.ok && out.svh == -1,
        "61s orbit age exceeds default 60s"
    );

    ssr.udi[0] = 96.0;
    let out = satpos_ssr(time, time, 1, &nav, &ssr, SsrReference::Apc, None, None);
    assert!(
        out.ok,
        "service-declared 96s UDI extends the orbit age gate"
    );

    let mut ssr = fill_ssr(time);
    ssr.deph[0] = 10.0;
    let out = satpos_ssr(time, time, 1, &nav, &ssr, SsrReference::Apc, None, None);
    assert!(
        !out.ok && out.svh == -1,
        "oversized orbit correction invalidates the sat"
    );
}
