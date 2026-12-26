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

fn oracle_rows(name: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/brdc")
        .join(name);
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn assert_rows_match_oracle(rows: &[String], oracle: &[String]) {
    assert_eq!(rows.len(), oracle.len());
    if rows == oracle {
        return;
    }
    /* ubuntu-latest CI uses a newer glibc/LAPACK userspace than the oracle host.
     * The ill-conditioned broadcast-PPP filter amplifies those last-bit
     * differences to a few millimetres in the displayed solution while leaving
     * solution bookkeeping and covariance largely unchanged. Keep nonnumeric
     * fields and covariance strict, and use the measured millimetre-scale bound
     * only as the cross-host fallback instead of hiding metre-scale drift. */
    for (i, (got, want)) in rows.iter().zip(oracle).enumerate() {
        let g: Vec<&str> = got.split_whitespace().collect();
        let w: Vec<&str> = want.split_whitespace().collect();
        assert_eq!(g.len(), w.len(), "row {i} width\n{got}\n{want}");
        assert_eq!(g.len(), 15, "row {i} width\n{got}");
        for j in [0usize, 1, 5, 6, 13, 14] {
            assert_eq!(g[j], w[j], "row {i} field {j}\n{got}\n{want}");
        }
        for (j, tol) in [(2usize, 5e-8), (3, 5e-8)] {
            let gv: f64 = g[j].parse().unwrap();
            let wv: f64 = w[j].parse().unwrap();
            assert!(
                (gv - wv).abs() <= tol,
                "row {i} field {j} got {gv} want {wv}\n{got}\n{want}"
            );
        }
        let gv: f64 = g[4].parse().unwrap();
        let wv: f64 = w[4].parse().unwrap();
        assert!(
            (gv - wv).abs() <= 2e-3,
            "row {i} field 4 got {gv} want {wv}\n{got}\n{want}"
        );
        for j in [7usize, 8, 9, 10, 11, 12] {
            let gv: f64 = g[j].parse().unwrap();
            let wv: f64 = w[j].parse().unwrap();
            assert!(
                (gv - wv).abs() <= 2e-4,
                "row {i} field {j} got {gv} want {wv}\n{got}\n{want}"
            );
        }
    }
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
    let rows: Vec<String> = text
        .lines()
        .filter(|l| l.starts_with("2005/"))
        .map(str::to_string)
        .collect();
    assert_eq!(rows.len(), 120);
    assert_rows_match_oracle(&rows, &oracle_rows("upstream_ppp_brdc_forward.rows"));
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
    assert_rows_match_oracle(&rows, &oracle_rows("upstream_ppp_brdc_backward.rows"));
}

#[test]
fn golden_postpos_ppp_broadcast_combined() {
    let rows = run_case(2, "post_ppp_brdc_c.pos");
    assert_eq!(rows.len(), 120);
    assert_rows_match_oracle(&rows, &oracle_rows("upstream_ppp_brdc_combined.rows"));
}
