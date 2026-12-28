//! fidelity: utest_nf_reject.c — nf outside 1..NFREQ exits non-zero with
//! "outside 1.." on stderr. This file covers the postpos library lane and the
//! `-f`/`--freq` CLI lanes; the rtksvrstart lane lives in mrtk-rtksvr.

use mrtk_post::postpos::postpos;
use std::process::Command;

#[test]
fn golden_nf_reject_postpos_library() {
    for bad in [0, -1, 6] {
        let mut popt = mrtk_opt::types::PrcOpt::default();
        popt.nf = bad;
        let stat = postpos(
            Default::default(),
            Default::default(),
            0.0,
            0.0,
            &popt,
            &Default::default(),
            &[],
            "",
            "",
            "",
        );
        assert_eq!(stat, -1, "postpos nf={bad} must reject before processing");
    }
}

#[test]
fn ssr2osr_modes_reject_until_implemented() {
    for mode in [10, 11] {
        let mut popt = mrtk_opt::types::PrcOpt::default();
        popt.mode = mode;
        let obs = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/07590920.05o");
        let nav = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/07590920.05n");
        let stat = postpos(
            Default::default(),
            Default::default(),
            0.0,
            0.0,
            &popt,
            &Default::default(),
            &[obs, nav],
            "/tmp/ssr2osr-reject-lib.pos",
            "",
            "",
        );
        assert_eq!(stat, -1, "postpos mode={mode} must reject before dispatch");

        let out = Command::new(env!("CARGO_BIN_EXE_mrtk"))
            .args([
                "post",
                "-p",
                &mode.to_string(),
                "-o",
                "/tmp/ssr2osr-reject.pos",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/07590920.05o"),
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/07590920.05n"),
            ])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("ssr2osr") && err.contains("not implemented"),
            "mode {mode}: status {:?} stderr '{err}'",
            out.status
        );
    }
}

#[test]
fn golden_nf_reject_cli() {
    for bad in [0, -1, 6] {
        for flag in ["-f", "--freq"] {
            let out = Command::new(env!("CARGO_BIN_EXE_mrtk"))
                .args([
                    "post",
                    flag,
                    &bad.to_string(),
                    "-p",
                    "0",
                    "-o",
                    "/tmp/nf.pos",
                    "/dev/null",
                ])
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success() && err.contains("outside 1.."),
                "{flag} {bad}: status {:?} stderr '{err}'",
                out.status
            );
        }
    }
    /* upstream sanity lane: -f 1 passes the range gate and reaches the
    no-input usage error. The singular message text is part of the oracle. */
    let out = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .args(["post", "-f", "1"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && !err.contains("outside 1..") && err.contains("no input file"),
        "-f 1 valid-range/no-input lane: status {:?} stderr '{err}'",
        out.status
    );

    /* sanity: a valid nf with inputs is accepted past the validation gate */
    let out = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .args([
            "post",
            "-f",
            "2",
            "-p",
            "0",
            "-o",
            "/tmp/nf.pos",
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/07590920.05o"),
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/07590920.05n"),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "-f 2 valid: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
