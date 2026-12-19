//! fidelity: tests/utest/t_gloeph.c — GLONASS nav parse + broadcast-vs-precise parity.
//! utest1: brdc0910.09g parses with geph records. utest6 core assertion: for GLO sat 21,
//! broadcast geph2pos positions differ from precise sp3 interpolation by < 10 m all day.
use mrtk_core::time::epoch2time;
use mrtk_io::rinex2_nav::read_rinex2_nav;
use mrtk_io::sig::satno;
use mrtk_io::sp3::read_sp3;
use mrtk_nav::peph::pephpos;
use mrtk_nav::satpos::{geph2pos, NavSys};
use std::path::Path;

fn data(f: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(f)
}

#[test]
fn utest1_parse_glonass_nav() {
    let nav = read_rinex2_nav(&data("brdc0910.09g")).unwrap();
    assert!(!nav.geph.is_empty(), "geph records parsed");
    // upstream counts ng>0; sanity: multiple satellites and epochs
    let sats: std::collections::BTreeSet<i32> = nav.geph.iter().map(|g| g.sat).collect();
    assert!(sats.len() > 10, "glo sats {}", sats.len());
}

#[test]
fn utest6_broadcast_vs_precise() {
    let nav = read_rinex2_nav(&data("brdc0910.09g")).unwrap();
    let peph = read_sp3(&data("igl15253.sp3")).unwrap();
    let sat = satno(NavSys::Glo, 21);
    let mut prec: Vec<_> = peph.iter().filter(|p| p.sat == sat).cloned().collect();
    prec.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    assert!(!prec.is_empty(), "sp3 has GLO R21");

    let ep0 = epoch2time(&[2009.0, 4.0, 1.0, 0.0, 0.0, 0.0]);
    let tint = 30.0;
    let nstep = (86400.0 / tint) as usize;
    let mut ncmp = 0;
    let mut maxd = 0.0f64;
    for i in 0..nstep {
        let t = ep0.timeadd(tint * i as f64);
        let Some(g) = nav.geph_for(sat, t) else {
            continue;
        };
        if g.taun.abs() > 1.0 {
            continue;
        }
        let sp = geph2pos(t, g);
        let Some((rs, _dts, _vare, _varc)) = pephpos(t, &prec) else {
            continue;
        };
        let d =
            ((sp.rs[0] - rs[0]).powi(2) + (sp.rs[1] - rs[1]).powi(2) + (sp.rs[2] - rs[2]).powi(2))
                .sqrt();
        maxd = maxd.max(d);
        // fidelity: upstream asserts norm(dr) < 10 m at every step
        assert!(d < 10.0, "step {} broadcast-precise {:.3} m", i, d);
        ncmp += 1;
    }
    eprintln!("compared {} steps, max diff {:.3} m", ncmp, maxd);
    assert!(ncmp > 2000, "enough comparisons {}", ncmp);
}
