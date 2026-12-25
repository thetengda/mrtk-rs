//! utest parity: t_postpos_status — postpos status semantics: tu-unit processing
//! (units without data are errors), %-keyword path expansion for rover/base.

use mrtk_core::time::epoch2time;
use mrtk_opt::types::PrcOpt;
use mrtk_post::postpos::postpos;
use std::path::Path;

fn rinex_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/rinex3")
}

fn count_sol(path: &Path) -> usize {
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    text.lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .count()
}

fn run(
    name: &str,
    ep0: [f64; 6],
    ep1: [f64; 6],
    tu: f64,
    infile: [&str; 2],
    outfile: &str,
    solfile: &str,
    rov: &str,
    base: &str,
    want_err: bool,
) {
    let mut popt = PrcOpt::default();
    popt.mode = 0; // PMODE_SINGLE
    popt.navsys = 0x01; // SYS_GPS
    let solpath = Path::new(solfile);
    let _ = std::fs::remove_file(solpath);
    let stat = postpos(
        epoch2time(&ep0),
        epoch2time(&ep1),
        0.0,
        tu,
        &popt,
        &Default::default(),
        &infile,
        outfile,
        rov,
        base,
    );
    let nsol = count_sol(solpath);
    if want_err {
        assert!(stat < 0, "{}: status {} expected < 0", name, stat);
    } else {
        assert_eq!(stat, 0, "{}: status {} expected 0", name, stat);
        assert!(nsol > 0, "{}: no solutions in {}", name, solfile);
    }
}

#[test]
fn golden_postpos_status() {
    let dir = rinex_dir();
    let obs = format!("{}/07590920.05o", dir.display());
    let key_r = format!("{}/%r0920.05o", dir.display());
    let key_b = format!("{}/%b0920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let d0 = [2005.0, 4.0, 2.0, 0.0, 0.0, 0.0];
    let d1 = [2005.0, 4.0, 2.0, 0.0, 59.0, 30.0];
    let b0 = [2005.0, 4.0, 1.0, 23.0, 40.0, 0.0];
    let b1 = [2005.0, 4.0, 2.0, 0.0, 19.0, 30.0];
    let a0 = [2005.0, 4.0, 2.0, 0.0, 40.0, 0.0];
    let a1 = [2005.0, 4.0, 2.0, 1.0, 19.0, 30.0];
    std::env::set_current_dir("/tmp").ok();

    // processing units
    run(
        "units, all with data",
        d0,
        d1,
        1200.0,
        [&obs, &nav],
        "status_units.pos",
        "status_units.pos",
        "",
        "",
        false,
    );
    run(
        "units, first without data",
        b0,
        b1,
        1200.0,
        [&obs, &nav],
        "status_before.pos",
        "status_before.pos",
        "",
        "",
        true,
    );
    run(
        "units, last without data",
        a0,
        a1,
        1200.0,
        [&obs, &nav],
        "status_after.pos",
        "status_after.pos",
        "",
        "",
        true,
    );
    // rover keyword
    run(
        "rovers, all with data",
        d0,
        d1,
        0.0,
        [&key_r, &nav],
        "status_r_%r.pos",
        "status_r_0759.pos",
        "0759",
        "",
        false,
    );
    run(
        "rovers, first without data",
        d0,
        d1,
        0.0,
        [&key_r, &nav],
        "status_r1_%r.pos",
        "status_r1_0759.pos",
        "XXXX 0759",
        "",
        true,
    );
    run(
        "rovers, last without data",
        d0,
        d1,
        0.0,
        [&key_r, &nav],
        "status_r2_%r.pos",
        "status_r2_0759.pos",
        "0759 XXXX",
        "",
        true,
    );
    // base station keyword
    run(
        "bases, all with data",
        d0,
        d1,
        0.0,
        [&key_b, &nav],
        "status_b_%b.pos",
        "status_b_0759.pos",
        "",
        "0759",
        false,
    );
    run(
        "bases, first without data",
        d0,
        d1,
        0.0,
        [&key_b, &nav],
        "status_b1_%b.pos",
        "status_b1_0759.pos",
        "",
        "XXXX 0759",
        true,
    );
    run(
        "bases, last without data",
        d0,
        d1,
        0.0,
        [&key_b, &nav],
        "status_b2_%b.pos",
        "status_b2_0759.pos",
        "",
        "0759 XXXX",
        true,
    );
}

#[test]
fn golden_postpos_interval_screening() {
    // upstream C oracle harness on the same input: ti=0 writes 120 solution
    // epochs, ti=60 writes 60 (the receiver clock drift in the RINEX epochs is
    // inside the non-OBS_100HZ DTTOL=0.025 screening tolerance).
    let dir = rinex_dir();
    let obs = format!("{}/07590920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let d0 = [2005.0, 4.0, 2.0, 0.0, 0.0, 0.0];
    let d1 = [2005.0, 4.0, 2.0, 0.0, 59.0, 30.0];
    std::env::set_current_dir("/tmp").ok();
    let mut popt = PrcOpt::default();
    popt.mode = 0;
    popt.navsys = 0x01;
    for out in ["status_ti0.pos", "status_ti60.pos"] {
        let _ = std::fs::remove_file(out);
    }
    let st0 = postpos(
        epoch2time(&d0),
        epoch2time(&d1),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[&obs, &nav],
        "status_ti0.pos",
        "",
        "",
    );
    let st60 = postpos(
        epoch2time(&d0),
        epoch2time(&d1),
        60.0,
        0.0,
        &popt,
        &Default::default(),
        &[&obs, &nav],
        "status_ti60.pos",
        "",
        "",
    );
    assert_eq!(st0, 0);
    assert_eq!(st60, 0);
    assert_eq!(count_sol(Path::new("status_ti0.pos")), 120);
    assert_eq!(count_sol(Path::new("status_ti60.pos")), 60);
}
