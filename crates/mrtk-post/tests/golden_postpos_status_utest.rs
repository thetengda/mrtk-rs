//! utest parity: t_postpos_status — postpos status semantics: tu-unit processing
//! (units without data are errors), %-keyword path expansion for rover/base.

use mrtk_core::time::epoch2time;
use mrtk_opt::types::{FilOpt, PrcOpt};
use mrtk_post::postpos::{postpos, postpos_with_solopt};
use std::path::Path;

fn rinex_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/rinex3")
        .canonicalize()
        .unwrap()
}

fn count_sol(path: &Path) -> usize {
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    text.lines()
        .filter(|l| !l.starts_with('%') && !l.trim().is_empty())
        .count()
}

fn llh_rows_text(text: &str) -> Vec<(f64, f64, f64)> {
    text.lines()
        .filter(|l| l.starts_with("2005/"))
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (
                f[2].parse().unwrap(),
                f[3].parse().unwrap(),
                f[4].parse().unwrap(),
            )
        })
        .collect()
}

fn llh_rows_file(path: &Path) -> Vec<(f64, f64, f64)> {
    llh_rows_text(&std::fs::read_to_string(path).unwrap())
}

#[allow(clippy::too_many_arguments)] // fidelity-shaped postpos test harness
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
    }
    assert!(nsol > 0, "{}: no solutions in {}", name, solfile);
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
fn postpos_multiple_valid_rovers_reproduce_upstream_unkeyed_output_overwrite() {
    /* upstream oracle (b9bf harness, two valid rover copies): `%r` input with
    rover list "0759 XXXX" and an output path without `%r` leaves 120 rows,
    not 240 — each successful session rewrites the header with fopen("wb"),
    so the later session overwrites the earlier one. Keyed output keeps one
    120-row file per rover. */
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_rovsess_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(src.join("07590920.05o"), dir.join("07590920.05o")).unwrap();
    std::fs::copy(src.join("07590920.05o"), dir.join("XXXX0920.05o")).unwrap();
    std::fs::copy(src.join("07590920.05n"), dir.join("07590920.05n")).unwrap();
    let input = format!("{}/%r0920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let mut popt = PrcOpt::default();
    popt.mode = 0;
    popt.navsys = 0x01;

    let out = dir.join("out.pos");
    let stat = postpos(
        mrtk_core::time::Gtime::default(),
        mrtk_core::time::Gtime::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[input.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "0759 XXXX",
        "",
    );
    assert_eq!(stat, 0);
    assert_eq!(count_sol(&out), 120);

    let keyed = dir.join("out_%r.pos");
    let stat = postpos(
        mrtk_core::time::Gtime::default(),
        mrtk_core::time::Gtime::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[input.as_str(), nav.as_str()],
        keyed.to_str().unwrap(),
        "0759 XXXX",
        "",
    );
    assert_eq!(stat, 0);
    assert_eq!(count_sol(&dir.join("out_0759.pos")), 120);
    assert_eq!(count_sol(&dir.join("out_XXXX.pos")), 120);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn golden_postpos_rtk_covariance_status() {
    let dir = rinex_dir();
    let rov = format!("{}/07590920.05o", dir.display());
    let bas = format!("{}/30400920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let mut popt = PrcOpt::default();
    popt.mode = 2; // PMODE_KINEMA
    popt.refpos = 3; // POSOPT_RINEX — explicit upstream base-position source
    popt.navsys = 0x01;
    std::env::set_current_dir("/tmp").ok();
    let _ = std::fs::remove_file("status_rtk.pos");
    let stat = postpos(
        mrtk_core::time::Gtime::default(),
        mrtk_core::time::Gtime::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[&rov, &bas, &nav],
        "status_rtk.pos",
        "",
        "",
    );
    assert_eq!(stat, 0);
    let rtk_text = std::fs::read_to_string("status_rtk.pos").unwrap();
    assert!(
        rtk_text.contains("% ref pos   : 35.132066140  139.624302130    75.8027\n"),
        "missing upstream ref pos header"
    );
    let line = rtk_text
        .lines()
        .find(|l| l.starts_with("2005/"))
        .unwrap()
        .to_string();
    let f: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(f[6], "7", "upstream common-satellite ns {line}");
    assert_eq!(&f[7..10], ["0.0058", "0.0044", "0.0136"], "cov {line}");
    assert_eq!(f[14], "24.9", "ratio {line}");
    let rows: Vec<Vec<&str>> = rtk_text
        .lines()
        .filter(|l| l.starts_with("2005/"))
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(
        rows[73][13], "0.01",
        "differential age row73 {:?}",
        rows[73]
    );
    assert_eq!(
        rows[66][13], "0.00",
        "float age quantization row66 {:?}",
        rows[66]
    );
    assert_eq!(
        rows[36][14], "77.9",
        "stale-vsat ratio row36 {:?}",
        rows[36]
    );
}

#[test]
fn golden_postpos_rtk_static_single_solution() {
    let dir = rinex_dir();
    let rov = format!("{}/07590920.05o", dir.display());
    let bas = format!("{}/30400920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let mut popt = PrcOpt::default();
    popt.mode = 3; // PMODE_STATIC
    popt.refpos = 3; // POSOPT_RINEX — explicit upstream base-position source
    popt.navsys = 0x01;
    let mut sopt = mrtk_opt::SolOpt::default();
    sopt.solstatic = 1; // upstream enum single
    std::env::set_current_dir("/tmp").ok();
    let _ = std::fs::remove_file("status_static.pos");
    let stat = postpos_with_solopt(
        mrtk_core::time::Gtime::default(),
        mrtk_core::time::Gtime::default(),
        0.0,
        0.0,
        &popt,
        &sopt,
        &Default::default(),
        &[&rov, &bas, &nav],
        "status_static.pos",
        "",
        "",
    );
    assert_eq!(stat, 0);
    let static_text = std::fs::read_to_string("status_static.pos").unwrap();
    let rows: Vec<&str> = static_text
        .lines()
        .filter(|l| l.starts_with("2005/"))
        .collect();
    assert_eq!(rows.len(), 1, "upstream solstatic single output");
    assert_eq!(
        rows[0],
        "2005/04/02 00:00:00.000   35.160875028  139.613838567    70.2786   1   5   0.0009   0.0007   0.0025  -0.0002  -0.0010   0.0009   0.01  739.4"
    );
}

#[test]
fn golden_postpos_rtk_static_units_aggregate_per_unit() {
    // upstream C oracle harness: postpos(ts=00:00,te=01:00,tu=1800) writes one
    // static-single row for each of the first two units. The exact-boundary
    // start at 01:00 is still an upstream processing unit; it has no data and
    // makes the final status -1 after the rows have been written.
    let dir = rinex_dir();
    let rov = format!("{}/07590920.05o", dir.display());
    let bas = format!("{}/30400920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let mut popt = PrcOpt::default();
    popt.mode = 3; // PMODE_STATIC
    popt.refpos = 3; // POSOPT_RINEX — explicit upstream base-position source
    popt.navsys = 0x01;
    let mut sopt = mrtk_opt::SolOpt::default();
    sopt.solstatic = 1;
    std::env::set_current_dir("/tmp").ok();
    let _ = std::fs::remove_file("status_static_tu.pos");
    let stat = postpos_with_solopt(
        epoch2time(&[2005.0, 4.0, 2.0, 0.0, 0.0, 0.0]),
        epoch2time(&[2005.0, 4.0, 2.0, 1.0, 0.0, 0.0]),
        0.0,
        1800.0,
        &popt,
        &sopt,
        &Default::default(),
        &[&rov, &bas, &nav],
        "status_static_tu.pos",
        "",
        "",
    );
    assert_eq!(stat, -1, "upstream exact-boundary empty unit status");
    let text = std::fs::read_to_string("status_static_tu.pos").unwrap();
    assert!(
        text.contains("% obs end   : 2005/04/02 00:29:30.0 GPST (week1316 520170.0s)"),
        "upstream first-unit reread determines the output header obs end"
    );
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
    assert_eq!(
        rows,
        [
            "2005/04/02 00:00:00.000   35.160875027  139.613838579    70.2780   1   6   0.0009   0.0006   0.0020   0.0003  -0.0004  -0.0003   0.00  210.5",
            "2005/04/02 00:30:00.000   35.160875030  139.613838566    70.2786   1   5   0.0016   0.0008   0.0046  -0.0007  -0.0015   0.0024   0.01  265.1",
        ],
        "upstream per-unit static oracle"
    );
}

#[test]
fn golden_postpos_rtk_backward_order() {
    let dir = rinex_dir();
    let rov = format!("{}/07590920.05o", dir.display());
    let bas = format!("{}/30400920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let mut popt = PrcOpt::default();
    popt.mode = 2; // PMODE_KINEMA
    popt.refpos = 3; // POSOPT_RINEX — explicit upstream base-position source
    popt.soltype = 1; // backward
    popt.navsys = 0x01;
    std::env::set_current_dir("/tmp").ok();
    let _ = std::fs::remove_file("status_back.pos");
    let stat = postpos(
        mrtk_core::time::Gtime::default(),
        mrtk_core::time::Gtime::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[&rov, &bas, &nav],
        "status_back.pos",
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string("status_back.pos").unwrap();
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
    assert_eq!(rows.len(), 120);
    assert_eq!(
        rows[0],
        "2005/04/02 00:59:30.000   35.160860581  139.613840538    66.9387   2   5   5.7873   1.0053  14.6865  -2.2665  -3.6316   9.1740   0.01    0.0"
    );
    assert_eq!(
        rows[2],
        "2005/04/02 00:58:30.000   35.160875452  139.613838470    70.3970   1   5   0.0547   0.0100   0.1401  -0.0219  -0.0353   0.0870   0.01   80.6"
    );
}

#[test]
fn golden_postpos_rtk_combined_smoothing() {
    let dir = rinex_dir();
    let rov = format!("{}/07590920.05o", dir.display());
    let bas = format!("{}/30400920.05o", dir.display());
    let nav = format!("{}/07590920.05n", dir.display());
    let mut popt = PrcOpt::default();
    popt.mode = 2; // PMODE_KINEMA
    popt.refpos = 3; // POSOPT_RINEX — explicit upstream base-position source
    popt.soltype = 2; // combined forward/backward
    popt.navsys = 0x01;
    std::env::set_current_dir("/tmp").ok();
    let _ = std::fs::remove_file("status_comb.pos");
    let stat = postpos(
        mrtk_core::time::Gtime::default(),
        mrtk_core::time::Gtime::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[&rov, &bas, &nav],
        "status_comb.pos",
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string("status_comb.pos").unwrap();
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
    assert_eq!(rows.len(), 120);
    assert_eq!(
        rows[0],
        "2005/04/02 00:00:00.000   35.160875019  139.613838551    70.2724   1   7   0.0041   0.0031   0.0096   0.0016  -0.0033  -0.0039   0.00   24.9"
    );
    assert_eq!(
        rows[1],
        "2005/04/02 00:00:30.000   35.160875013  139.613838581    70.2657   1   7   0.0041   0.0031   0.0096   0.0016  -0.0033  -0.0039   0.00   40.6"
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

    let reference = llh_rows_text(include_str!(
        "../../../tests/reference/spp_rinex2_0759_ti0_reference_c.pos"
    ));
    let got = llh_rows_file(Path::new("status_ti0.pos"));
    assert_eq!(got.len(), reference.len());
    let mut sum3d = 0.0;
    let mut max3d = 0.0f64;
    for ((rlat, rlon, rh), (lat, lon, h)) in reference.iter().zip(got.iter()) {
        let dlat = (lat - rlat) * 111320.0;
        let dlon = (lon - rlon) * 111320.0 * rlat.to_radians().cos();
        let dh = h - rh;
        let d3 = (dlat * dlat + dlon * dlon + dh * dh).sqrt();
        sum3d += d3;
        max3d = max3d.max(d3);
    }
    let mean3d = sum3d / got.len() as f64;
    assert!(mean3d < 0.01, "mean 3D vs upstream {mean3d}");
    assert!(max3d < 0.03, "max 3D vs upstream {max3d}");

    // upstream IONOOPT_OFF/TROPOPT_OFF still carry fixed 5 m/3 m a-priori
    // uncertainty in the measurement variance. On this oracle all 120 epochs
    // match at display precision for both positions and ENU covariance values.
    let reference_text =
        include_str!("../../../tests/reference/spp_rinex2_0759_ti0_reference_c.pos");
    let reference_rows: Vec<Vec<&str>> = reference_text
        .lines()
        .filter(|l| l.starts_with("2005/"))
        .map(|l| l.split_whitespace().collect())
        .collect();
    let rust_text = std::fs::read_to_string("status_ti0.pos").unwrap();
    let rust_rows: Vec<Vec<&str>> = rust_text
        .lines()
        .filter(|l| l.starts_with("2005/"))
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(rust_rows.len(), reference_rows.len());
    for (k, (rr, ur)) in reference_rows.iter().zip(rust_rows.iter()).enumerate() {
        assert_eq!(ur[2..5], rr[2..5], "epoch {k} position display mismatch");
        assert_eq!(
            ur[7..13],
            rr[7..13],
            "epoch {k} covariance display mismatch"
        );
    }
    let expected_text = reference_text.replace(
        "/home/ubuntu/repos/mrtk-rs/tests/data/rinex3",
        rinex_dir().to_str().unwrap(),
    );
    assert_eq!(
        rust_text, expected_text,
        "full upstream solution file bytes"
    );
}

#[test]
fn postpos_expands_input_and_output_time_keywords() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_timekeys_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let obs_dst = dir.join("2005040200.05o");
    std::fs::copy(src.join("07590920.05o"), &obs_dst).unwrap();
    let obs_pattern = dir.join("%Y%m%d%h.05o");
    let obs_pattern = obs_pattern.to_string_lossy().into_owned();
    let nav = format!("{}/07590920.05n", src.display());
    let out_pattern = dir.join("sol_%Y%m%d%h.pos");
    let out_pattern_s = out_pattern.to_string_lossy().into_owned();
    let out_concrete = dir.join("sol_2005040200.pos");
    let _ = std::fs::remove_file(&out_concrete);
    let mut popt = PrcOpt::default();
    popt.mode = 0;
    popt.navsys = 0x01;
    let stat = postpos(
        epoch2time(&[2005.0, 4.0, 2.0, 0.0, 0.0, 0.0]),
        epoch2time(&[2005.0, 4.0, 2.0, 0.0, 59.0, 30.0]),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[obs_pattern.as_str(), nav.as_str()],
        &out_pattern_s,
        "",
        "",
    );
    assert_eq!(stat, 0);
    assert!(count_sol(&out_concrete) > 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_input_time_keywords_expand_across_session_span() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_timespan_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    /* upstream reppaths enumerates keyword-expanded input names across the
    session, so the hour-01 path is read even though the data inside the copy
    is the same hour-00 RINEX stream. */
    std::fs::copy(src.join("07590920.05o"), dir.join("2005040201.05o")).unwrap();
    let obs_pattern = dir.join("%Y%m%d%h.05o").to_string_lossy().into_owned();
    let nav = format!("{}/07590920.05n", src.display());
    let out = dir.join("span.pos");
    let out_s = out.to_string_lossy().into_owned();
    let mut popt = PrcOpt::default();
    popt.mode = 0;
    popt.navsys = 0x01;
    let stat = postpos(
        epoch2time(&[2005.0, 4.0, 2.0, 0.0, 0.0, 0.0]),
        epoch2time(&[2005.0, 4.0, 2.0, 1.0, 0.0, 0.0]),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[obs_pattern.as_str(), nav.as_str()],
        &out_s,
        "",
        "",
    );
    assert_eq!(stat, 0);
    assert!(count_sol(&out) > 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(
        text.contains(&format!("% inp file  : {}/2005040200.05o\n", dir.display())),
        "upstream headers enumerate the first expanded input path even when missing"
    );
    assert!(
        text.contains(&format!("% inp file  : {}/2005040201.05o\n", dir.display())),
        "upstream headers enumerate the second expanded input path"
    );
    assert!(
        !text.contains("% inp file  : %Y"),
        "the header must not expose the unexpanded time-keyword pattern"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_first_empty_unit_still_appends_later_rows_without_header() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_firstmissing_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let obs = format!("{}/07590920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let out = dir.join("firstmissing.pos");
    let mut popt = PrcOpt::default();
    popt.mode = 0;
    popt.navsys = 0x01;
    let stat = postpos(
        epoch2time(&[2005.0, 4.0, 1.0, 23.0, 40.0, 0.0]),
        epoch2time(&[2005.0, 4.0, 2.0, 0.0, 19.0, 30.0]),
        0.0,
        1200.0,
        &popt,
        &Default::default(),
        &[obs.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, -1);
    let text = std::fs::read_to_string(&out).expect("later units must still be written");
    assert!(
        !text.starts_with('%'),
        "upstream consumes the one-shot header flag on the empty first unit"
    );
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
    assert_eq!(rows.len(), 40);
    assert_eq!(
        rows.first().copied(),
        Some("2005/04/02 00:00:00.000   35.160868346  139.613825769    83.8246   5   7   5.8171   4.4367  12.7659   1.7120  -5.1463  -3.1490   0.00    0.0")
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_fixed_mode_pins_explicit_rover_position() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_fixed_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rov = format!("{}/07590920.05o", src.display());
    let base = format!("{}/30400920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let out = dir.join("fixed.pos");
    let mut popt = PrcOpt::default();
    popt.mode = 5; // PMODE_FIXED
    popt.navsys = 0x01;
    popt.rovpos = 0; // POSOPT_POS — explicit ECEF ru
    popt.refpos = 0; // POSOPT_POS — explicit ECEF rb
    popt.ru = [-3976219.5082, 3382372.5671, 3652512.9849];
    popt.rb = [-3978242.4348, 3382841.1715, 3649902.7667];
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[rov.as_str(), base.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(
        "% ref pos   : 35.132066140  139.624302130    75.8027
"
    ));
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
    assert_eq!(rows.len(), 120);
    assert_eq!(
        rows[0],
        "2005/04/02 00:00:00.000   35.160875039  139.613837253    70.1535   2   7   0.0001   0.0001   0.0001   0.0000  -0.0000  -0.0000   0.00    1.2"
    );
    assert!(
        rows.iter()
            .all(|l| l.split_whitespace().skip(2).take(3).collect::<Vec<_>>()
                == rows[0]
                    .split_whitespace()
                    .skip(2)
                    .take(3)
                    .collect::<Vec<_>>()),
        "upstream fixed mode keeps the rover position pinned at the explicit position"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_fixed_mode_rovpos_single_averages_rover_spp_position() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_fixedave_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rov = format!("{}/07590920.05o", src.display());
    let base = format!("{}/30400920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let out = dir.join("fixedave.pos");
    let mut popt = PrcOpt::default();
    popt.mode = 5;
    popt.navsys = 0x01;
    popt.rovpos = 1; // POSOPT_SINGLE — upstream avepos over rover observations
    popt.refpos = 0;
    popt.rb = [-3978242.4348, 3382841.1715, 3649902.7667];
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[rov.as_str(), base.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
    assert_eq!(rows.len(), 120);
    assert_eq!(
        rows[0],
        "2005/04/02 00:00:00.000   35.160875726  139.613835483    70.6039   2   7   0.0001   0.0001   0.0001   0.0000  -0.0000  -0.0000   0.00    1.1"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_fixed_mode_rovpos_rinex_and_file_match_upstream_oracle() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_fixedsrc_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rov = format!("{}/07590920.05o", src.display());
    let base = format!("{}/30400920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let stapos = dir.join("stations.pos");
    std::fs::write(
        &stapos,
        "35.160875038803 139.613837252781 70.153460297734 0759
",
    )
    .unwrap();
    for (rovpos, name) in [(3, "rinex"), (2, "file")] {
        let out = dir.join(format!("fixed_{name}.pos"));
        let mut popt = PrcOpt::default();
        popt.mode = 5;
        popt.navsys = 0x01;
        popt.rovpos = rovpos;
        popt.refpos = 0;
        popt.rb = [-3978242.4348, 3382841.1715, 3649902.7667];
        let fopt = FilOpt {
            stapos: stapos.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let stat = postpos(
            Default::default(),
            Default::default(),
            0.0,
            0.0,
            &popt,
            &fopt,
            &[rov.as_str(), base.as_str(), nav.as_str()],
            out.to_str().unwrap(),
            "",
            "",
        );
        assert_eq!(stat, 0, "{name}");
        let text = std::fs::read_to_string(&out).unwrap();
        let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
        assert_eq!(rows.len(), 120, "{name}");
        assert_eq!(
            rows[0],
            "2005/04/02 00:00:00.000   35.160875039  139.613837253    70.1535   2   7   0.0001   0.0001   0.0001   0.0000  -0.0000  -0.0000   0.00    1.2",
            "{name}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

fn write_delta_copy(src: &Path, dst: &Path, h: f64, e: f64, n: f64) {
    let text = std::fs::read_to_string(src).unwrap();
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.contains("ANTENNA: DELTA H/E/N") {
            lines.push(format!(
                "{h:14.4}{e:14.4}{n:14.4}                  ANTENNA: DELTA H/E/N"
            ));
        } else {
            lines.push(line.to_string());
        }
    }
    std::fs::write(
        dst,
        lines.join(
            "
",
        ) + "
",
    )
    .unwrap();
}

#[test]
fn postpos_rinex_positions_apply_antenna_delta_hen() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_antdelta_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rov_copy = dir.join("rov.05o");
    let base_copy = dir.join("base.05o");
    write_delta_copy(&src.join("07590920.05o"), &rov_copy, 1.0, 0.5, -0.25);
    write_delta_copy(&src.join("30400920.05o"), &base_copy, 2.0, -0.5, 0.75);
    let rov = rov_copy.to_string_lossy().into_owned();
    let base = base_copy.to_string_lossy().into_owned();
    let nav = format!("{}/07590920.05n", src.display());

    let mut fixed_opt = PrcOpt::default();
    fixed_opt.mode = 5;
    fixed_opt.navsys = 0x01;
    fixed_opt.rovpos = 3;
    fixed_opt.refpos = 0;
    fixed_opt.rb = [-3978242.4348, 3382841.1715, 3649902.7667];
    let fixed_out = dir.join("fixed_delta.pos");
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &fixed_opt,
        &Default::default(),
        &[rov.as_str(), base.as_str(), nav.as_str()],
        fixed_out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&fixed_out).unwrap();
    let first = text.lines().find(|l| l.starts_with("2005/")).unwrap();
    assert_eq!(
        first,
        "2005/04/02 00:00:00.000   35.160872785  139.613842741    71.1535   2   7   0.0001   0.0001   0.0001   0.0000  -0.0000  -0.0000   0.00    1.1"
    );

    let mut kin_opt = PrcOpt::default();
    kin_opt.mode = 2;
    kin_opt.navsys = 0x01;
    kin_opt.refpos = 3;
    let kin_out = dir.join("kin_base_delta.pos");
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &kin_opt,
        &Default::default(),
        &[rov.as_str(), base.as_str(), nav.as_str()],
        kin_out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&kin_out).unwrap();
    assert!(text.contains(
        "% ref pos   : 35.132072901  139.624296644    77.8027
"
    ));
    let first = text.lines().find(|l| l.starts_with("2005/")).unwrap();
    assert_eq!(
        first,
        "2005/04/02 00:00:00.000   35.160881769  139.613833066    72.2711   1   7   0.0058   0.0044   0.0136   0.0022  -0.0047  -0.0055   0.00   24.7"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_moving_base_estimates_base_position_each_epoch() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_moveb_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rov = format!("{}/07590920.05o", src.display());
    let base = format!("{}/30400920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let out = dir.join("moveb.pos");
    let mut popt = PrcOpt::default();
    popt.mode = 4; // PMODE_MOVEB — upstream estimates base by SPP every epoch
    popt.navsys = 0x01;
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[rov.as_str(), base.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(
        !text.contains("% ref pos   :"),
        "moving-base output has no fixed ref-pos header upstream"
    );
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
    assert_eq!(rows.len(), 120);
    assert_eq!(
        rows[0],
        "2005/04/02 00:00:00.000   35.160871783  139.613833798    70.1737   1   7   0.0058   0.0044   0.0136   0.0022  -0.0047  -0.0055   0.00   24.9"
    );
    assert_eq!(
        rows[1],
        "2005/04/02 00:00:30.000   35.160872049  139.613830843    70.3262   1   7   0.0058   0.0044   0.0136   0.0022  -0.0046  -0.0055   0.00   40.5"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_creates_missing_output_directories() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_createdir_{}", std::process::id()));
    let nested = dir.join("missing").join("deep");
    let out = nested.join("out.pos");
    let rov = format!("{}/07590920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &PrcOpt::default(),
        &Default::default(),
        &[rov.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    assert!(
        out.exists(),
        "upstream createdir recursively creates output parents"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_refpos_rtcm_is_postpos_noop_lane_upstream() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_refpos_rtcm_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rov = format!("{}/07590920.05o", src.display());
    let base = format!("{}/30400920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let out = dir.join("refpos_rtcm.pos");
    let mut popt = PrcOpt::default();
    popt.mode = 2;
    popt.navsys = 0x01;
    popt.refpos = 4; // POSOPT_RTCM: consumed by rtksvr, not postpos antpos upstream
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[rov.as_str(), base.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(
        "% ref pos   :-90.000000000    0.000000000 -6378137.0000
"
    ));
    assert_eq!(text.lines().filter(|l| l.starts_with("2005/")).count(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_output_time_keywords_split_solution_units() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_outsplit_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rov = format!("{}/07590920.05o", src.display());
    let base = format!("{}/30400920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let pattern = dir
        .join("split_%Y%m%d%h%M.pos")
        .to_string_lossy()
        .into_owned();
    let first_path = dir.join("split_200504020000.pos");
    let second_path = dir.join("split_200504020030.pos");
    let mut popt = PrcOpt::default();
    popt.mode = 2;
    popt.navsys = 0x01;
    popt.refpos = 3;
    let stat = postpos(
        epoch2time(&[2005.0, 4.0, 2.0, 0.0, 0.0, 0.0]),
        epoch2time(&[2005.0, 4.0, 2.0, 0.0, 59.0, 30.0]),
        0.0,
        1800.0,
        &popt,
        &Default::default(),
        &[rov.as_str(), base.as_str(), nav.as_str()],
        &pattern,
        "",
        "",
    );
    assert_eq!(stat, 0);
    for (path, first, last, n) in [
        (
            &first_path,
            "2005/04/02 00:00:00.000   35.160875019  139.613838551    70.2724   1   7   0.0058   0.0044   0.0136   0.0022  -0.0047  -0.0055   0.00   24.9",
            "2005/04/02 00:29:30.000   35.160874999  139.613838577    70.2791   1   6   0.0066   0.0042   0.0142   0.0024  -0.0019   0.0035   0.00  151.4",
            60,
        ),
        (
            &second_path,
            "2005/04/02 00:30:00.000   35.160875035  139.613838609    70.2798   1   6   0.0067   0.0042   0.0143   0.0024  -0.0018   0.0037   0.00   15.3",
            "2005/04/02 00:59:30.000   35.160875203  139.613838563    70.2993   1   5   0.0684   0.0116   0.1739  -0.0268  -0.0430   0.1086   0.01  297.5",
            60,
        ),
    ] {
        let text = std::fs::read_to_string(path).unwrap_or_else(|_| panic!("missing {}", path.display()));
        assert!(text.contains("% ref pos   :"), "{} lacks a unit header", path.display());
        let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("2005/")).collect();
        assert_eq!(rows.len(), n, "{} row count", path.display());
        assert_eq!(rows.first().copied(), Some(first));
        assert_eq!(rows.last().copied(), Some(last));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_refpos_pos_uses_explicit_ecef_base_position() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_refpos_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    /* corrupt the copied base RINEX header. POSOPT_POS must ignore it and use
    the explicitly configured ECEF rb instead. */
    let base_text = std::fs::read_to_string(src.join("30400920.05o")).unwrap();
    let corrupted = base_text.replacen(
        " -3978242.4348  3382841.1715  3649902.7667",
        " -3977242.4348  3382841.1715  3649902.7667",
        1,
    );
    let base = dir.join("base.05o");
    std::fs::write(&base, corrupted).unwrap();
    let rov = format!("{}/07590920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let out = dir.join("refpos.pos");
    let mut popt = PrcOpt::default();
    popt.mode = 2;
    popt.navsys = 0x01;
    popt.refpos = 0; // POSOPT_POS — rb is already ECEF after config conversion
    popt.rb = [-3978242.4348, 3382841.1715, 3649902.7667];
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[rov.as_str(), base.to_str().unwrap(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(
        text.contains(
            "% ref pos   : 35.132066140  139.624302130    75.8027
"
        ),
        "POSOPT_POS header must use explicit rb, not the corrupted RINEX header"
    );
    let first = text.lines().find(|l| l.starts_with("2005/")).unwrap();
    assert_eq!(
        first,
        "2005/04/02 00:00:00.000   35.160875019  139.613838551    70.2724   1   7   0.0058   0.0044   0.0136   0.0022  -0.0047  -0.0055   0.00   24.9"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_refpos_file_reads_station_position_by_marker_name() {
    let src = rinex_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_post_posfile_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let posfile = dir.join("stations.pos");
    std::fs::write(
        &posfile,
        "35.132066140471 139.624302130173 75.802664857358 3040 % base\n",
    )
    .unwrap();
    let rov = format!("{}/07590920.05o", src.display());
    let bas = format!("{}/30400920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let out = dir.join("posfile.pos");
    let mut popt = PrcOpt::default();
    popt.mode = 2;
    popt.navsys = 0x01;
    popt.refpos = 2; // POSOPT_FILE
    let mut fopt = mrtk_opt::types::FilOpt::default();
    fopt.stapos = posfile.to_string_lossy().into_owned();
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &fopt,
        &[rov.as_str(), bas.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("% ref pos   : 35.132066140  139.624302130    75.8027\n"));
    let first = text.lines().find(|l| l.starts_with("2005/")).unwrap();
    assert_eq!(
        first,
        "2005/04/02 00:00:00.000   35.160875019  139.613838551    70.2724   1   7   0.0058   0.0044   0.0136   0.0022  -0.0047  -0.0055   0.00   24.9"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn postpos_refpos_single_averages_base_spp_positions() {
    let src = rinex_dir();
    let rov = format!("{}/07590920.05o", src.display());
    let bas = format!("{}/30400920.05o", src.display());
    let nav = format!("{}/07590920.05n", src.display());
    let out = std::env::temp_dir().join(format!("mrtk_post_avesingle_{}.pos", std::process::id()));
    let _ = std::fs::remove_file(&out);
    let mut popt = PrcOpt::default();
    popt.mode = 2;
    popt.navsys = 0x01;
    popt.refpos = 1; // POSOPT_SINGLE — upstream avepos
    let stat = postpos(
        Default::default(),
        Default::default(),
        0.0,
        0.0,
        &popt,
        &Default::default(),
        &[rov.as_str(), bas.as_str(), nav.as_str()],
        out.to_str().unwrap(),
        "",
        "",
    );
    assert_eq!(stat, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("% ref pos   : 35.132065727  139.624300008    75.9723\n"));
    let first = text.lines().find(|l| l.starts_with("2005/")).unwrap();
    assert_eq!(
        first,
        "2005/04/02 00:00:00.000   35.160874604  139.613836429    70.4418   1   7   0.0058   0.0044   0.0136   0.0022  -0.0047  -0.0055   0.00   24.9"
    );
    let _ = std::fs::remove_file(out);
}
