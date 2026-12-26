//! utest parity lane: broadcast-only PPP postprocessing (EPHOPT_BRDC/CORR_NONE).
//! upstream oracle: b9bf direct postpos harness on RINEX2 0759 rover+nav,
//! PMODE_PPP_KINEMA, IONOOPT_EST/TROPOPT_EST, forward/backward/combined soltypes.

use mrtk_opt::types::PrcOpt;
use mrtk_post::postpos::postpos;
use std::path::Path;

fn rinex_file(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/rinex3")
        .join(name)
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn fields(row: &str) -> Vec<&str> {
    row.split_whitespace().collect()
}

fn assert_pos_close(row: &str, lat: f64, lon: f64, h: f64, tol_ll: f64, tol_h: f64) {
    let f = fields(row);
    assert!(
        (f[2].parse::<f64>().unwrap() - lat).abs() <= tol_ll,
        "lat {row}"
    );
    assert!(
        (f[3].parse::<f64>().unwrap() - lon).abs() <= tol_ll,
        "lon {row}"
    );
    assert!(
        (f[4].parse::<f64>().unwrap() - h).abs() <= tol_h,
        "height {row}"
    );
}

#[test]
fn golden_postpos_ppp_broadcast_forward() {
    let rov = rinex_file("07590920.05o");
    let nav = rinex_file("07590920.05n");
    let mut popt = PrcOpt::default();
    popt.mode = 6; // PMODE_PPP_KINEMA
    popt.navsys = 0x01;
    popt.nf = 2;
    popt.ionoopt = 4; // IONOOPT_EST
    popt.tropopt = 3; // TROPOPT_EST
    popt.modear = 0; // ARMODE_OFF
    popt.correction = 0; // CORR_NONE
    popt.sateph = 0; // EPHOPT_BRDC
    std::env::set_current_dir("/tmp").ok();
    let _ = std::fs::remove_file("post_ppp_brdc.pos");
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[&rov, &nav],
        "post_ppp_brdc.pos",
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string("post_ppp_brdc.pos").unwrap();
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
    assert_eq!(rows.len(), 120);
    assert_eq!(
        rows[0],
        "2005/04/02 00:00:00.000   35.160876224  139.613819977    72.5054   6   7   1.7124   1.3157   4.0290   0.6602  -1.3755  -1.6227   0.00    0.0"
    );
    /* first epoch is byte-exact. Later epochs currently differ only by
    sub-millimetre filter-state rounding (documented in ledger); keep tight
    numeric oracle bounds rather than hiding that residual. */
    assert_pos_close(rows[2], 35.160868346, 139.613820281, 75.1432, 3e-9, 4e-4);
    assert_pos_close(
        rows.last().copied().unwrap(),
        35.160855260,
        139.613841132,
        65.1523,
        3e-9,
        4e-4,
    );
}

fn run_case(soltype: i32, outfile: &str) -> Vec<String> {
    let rov = rinex_file("07590920.05o");
    let nav = rinex_file("07590920.05n");
    let mut popt = PrcOpt::default();
    popt.mode = 6;
    popt.soltype = soltype;
    popt.navsys = 0x01;
    popt.nf = 2;
    popt.ionoopt = 4;
    popt.tropopt = 3;
    popt.modear = 0;
    popt.correction = 0;
    popt.sateph = 0;
    std::env::set_current_dir("/tmp").ok();
    let _ = std::fs::remove_file(outfile);
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[&rov, &nav],
        outfile,
        "",
        "",
    );
    assert_eq!(stat, 0);
    std::fs::read_to_string(outfile)
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("2005/"))
        .map(str::to_string)
        .collect()
}

#[test]
fn golden_postpos_ppp_broadcast_backward() {
    let rows = run_case(1, "post_ppp_brdc_b.pos");
    assert_eq!(rows.len(), 120);
    assert_eq!(
        rows[0],
        "2005/04/02 00:59:30.000   35.160906333  139.613829670    80.7672   6   5  13.2064   2.4417  33.3219  -5.1311  -8.2326  20.7997   0.00    0.0"
    );
    assert_pos_close(
        rows.last().unwrap(),
        35.160865308,
        139.613831008,
        67.3372,
        1e-7,
        3e-3,
    );
}

#[test]
fn golden_postpos_ppp_broadcast_combined() {
    let rows = run_case(2, "post_ppp_brdc_c.pos");
    assert_eq!(rows.len(), 120);
    assert_pos_close(&rows[0], 35.160865312, 139.613830984, 67.3445, 1e-7, 1e-2);
    assert_pos_close(&rows[1], 35.160865383, 139.613831257, 67.4054, 1e-7, 1e-2);
    assert_pos_close(
        rows.last().unwrap(),
        35.160855282,
        139.613841129,
        65.1595,
        3e-8,
        1e-3,
    );
}
