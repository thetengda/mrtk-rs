//! fidelity: utest_nf_reject.c CLI lane — nf outside 1..NFREQ exits non-zero
//! with "outside 1.." on stderr. (the rtksvrstart library lane lands with the
//! rtksvr subsystem; postpos's own rejection is covered by the CLI path)

use std::process::Command;

#[test]
fn golden_nf_reject_cli() {
    for bad in [0, -1, 6] {
        let out = Command::new(env!("CARGO_BIN_EXE_mrtk"))
            .args([
                "post",
                "-f",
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
            "-f {bad}: status {:?} stderr '{err}'",
            out.status
        );
    }
    /* sanity: a valid nf is accepted past the validation gate */
    let out = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .args([
            "post",
            "-f",
            "2",
            "-p",
            "0",
            "-o",
            "/tmp/nf.pos",
            "/home/ubuntu/repos/mrtklib/tests/data/rtklib/rinex/07590920.05o",
            "/home/ubuntu/repos/mrtklib/tests/data/rtklib/rinex/07590920.05n",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "-f 2 valid: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
