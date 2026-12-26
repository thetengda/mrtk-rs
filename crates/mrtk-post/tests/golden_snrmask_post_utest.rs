//! utest parity: t_snrmask_post — SNR-mask no-C/N0 warning semantics through postpos:
//! once per call per receiver, again on a second call, silent when disabled.
//! Warnings are captured through an ignored child test run with --nocapture,
//! reproducing the upstream stderr-file assertions without changing production code.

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
    popt.snrmask.mask = [[30.0; 9]; 5];
    popt.snrmask.ena[0] = 1;
    // 4 tu-sessions; exact warning counts are asserted by the child-capture test below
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

fn run_child_capture() -> String {
    let dir = std::env::temp_dir().join(format!("mrtk_snrmask_child_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "snrmask_warning_child",
            "--ignored",
            "--nocapture",
        ])
        .current_dir(&dir)
        .env("MRTK_SNRMASK_CHILD", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "warning child failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn warn_count(section: &str, receiver: &str) -> usize {
    let needle = format!(
        "SNR mask is enabled for the {} but its observations have no C/N0",
        receiver
    );
    section.matches(&needle).count()
}

fn capture_section<'a>(stderr: &'a str, name: &str) -> &'a str {
    let begin = format!("@@{name}-begin");
    let end = format!("@@{name}-end");
    let a = stderr
        .find(&begin)
        .unwrap_or_else(|| panic!("missing {begin}"))
        + begin.len();
    let b = stderr[a..]
        .find(&end)
        .unwrap_or_else(|| panic!("missing {end}"))
        + a;
    &stderr[a..b]
}

#[test]
fn snrmask_warning_counts_match_upstream_stderr_assertions() {
    let stderr = run_child_capture();
    let sessions = capture_section(&stderr, "sessions");
    assert_eq!(warn_count(sessions, "rover"), 1, "4 sessions warn once");
    assert_eq!(warn_count(sessions, "base"), 0);
    let again = capture_section(&stderr, "again");
    assert_eq!(
        warn_count(again, "rover"),
        1,
        "second postpos call warns again"
    );
    assert_eq!(warn_count(again, "base"), 0);
    let off = capture_section(&stderr, "off");
    assert_eq!(warn_count(off, "rover"), 0);
    assert_eq!(warn_count(off, "base"), 0);
    let base = capture_section(&stderr, "base");
    assert_eq!(warn_count(base, "rover"), 0);
    assert_eq!(warn_count(base, "base"), 1);
}

#[test]
#[ignore]
fn snrmask_warning_child() {
    if std::env::var("MRTK_SNRMASK_CHILD").is_err() {
        return;
    }
    let dir = rinex_dir();
    let rov = format!("{}/07590920.05o", dir.display());
    let bas = format!("{}/30400920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let mut popt = PrcOpt::default();
    popt.mode = 0;
    popt.navsys = 0x01;
    popt.elmin = 15.0f64.to_radians();
    popt.refpos = 3;
    popt.snrmask.mask = [[30.0; 9]; 5];
    popt.snrmask.ena[0] = 1;

    eprintln!("@@sessions-begin");
    assert!(run("sessions", &popt, 600.0, &[&rov, &nav]) > 0);
    eprintln!("@@sessions-end");
    eprintln!("@@again-begin");
    assert!(run("again", &popt, 0.0, &[&rov, &nav]) > 0);
    eprintln!("@@again-end");
    popt.snrmask.ena[0] = 0;
    eprintln!("@@off-begin");
    assert!(run("off", &popt, 0.0, &[&rov, &nav]) > 0);
    eprintln!("@@off-end");
    popt.mode = 1;
    popt.snrmask.ena[1] = 1;
    eprintln!("@@base-begin");
    assert!(run("base", &popt, 0.0, &[&rov, &bas, &nav]) > 0);
    eprintln!("@@base-end");
}
