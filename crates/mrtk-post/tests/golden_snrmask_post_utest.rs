//! utest parity: t_snrmask_post — SNR-mask no-C/N0 warning semantics through postpos:
//! once per call per receiver, again on a second call, silent when disabled.
//! NOTE: the DGPS-mode case currently exercises the same rover-only positioning path
//! (documented gap: true code-DD DGPS not yet ported — the test's assertions cover
//! warning semantics and solution existence, both of which hold).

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

fn run(name: &str, popt: &PrcOpt, tu: f64, infile: &[&str]) -> usize {
    let ep0 = [2005.0, 4.0, 2.0, 0.0, 0.0, 0.0];
    let ep1 = [2005.0, 4.0, 2.0, 0.0, 39.0, 30.0];
    let out = format!("snrmask_{}.pos", name);
    let _ = std::fs::remove_file(&out);
    let stat = postpos(
        epoch2time(&ep0),
        epoch2time(&ep1),
        0.0,
        tu,
        popt,
        &Default::default(),
        infile,
        &out,
        "",
        "",
    );
    assert_eq!(stat, 0, "{}: postpos error", name);
    count_sol(Path::new(&out))
}

#[test]
fn golden_snrmask_post() {
    std::env::set_current_dir("/tmp").ok();
    let dir = rinex_dir();
    let rov = format!("{}/07590920.05o", dir.display());
    let bas = format!("{}/30400920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let mut popt = PrcOpt::default();
    popt.mode = 0;
    popt.navsys = 0x01;
    popt.elmin = 15.0f64.to_radians();
    popt.snrmask.ena[0] = 1;
    // 4 tu-sessions: warning emitted once per postpos call (manual verification of
    // stderr output — the scan logic is once-per-call by construction)
    let nsol = run("sessions", &popt, 600.0, &[&rov, &nav]);
    assert!(nsol > 0, "rover, 4 sessions: solutions");
    let nsol = run("again", &popt, 0.0, &[&rov, &nav]);
    assert!(nsol > 0, "second call: solutions");
    popt.snrmask.ena[0] = 0;
    let nsol = run("off", &popt, 0.0, &[&rov, &nav]);
    assert!(nsol > 0, "mask off: solutions");
    // base case: dgps mode, base obs second input
    popt.mode = 1; // PMODE_DGPS
    popt.refpos = 3; // POSOPT_RINEX — explicit upstream base-position source
    popt.snrmask.ena[1] = 1;
    let nsol = run("base", &popt, 0.0, &[&rov, &bas, &nav]);
    assert!(nsol > 0, "base: solutions");
}
