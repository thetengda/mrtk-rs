//! Internal CLI regression lane: mrtk post with a damaged Bias-SINEX keeps
//! running (exit 0) and reports on stderr. This is the CLI-facing slice of
//! upstream `develop @ b9bf8206` `tests/utest/utest_bias_incoherent.c`; the
//! reader/fingerprint assertions live in mrtk-io.

use std::process::Command;

#[test]
fn golden_bias_incoherent_cli() {
    let dir = std::env::temp_dir().join(format!("mrtk-bia-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    /* one byte in every 200 replaced by '?' */
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/COD0MGXFIN_2026021_01D_OSB_recvbias.BIA"
    ))
    .unwrap();
    let mut bad = Vec::new();
    for (i, &c) in bytes.iter().enumerate() {
        if i % 200 == 0 && c != b'\n' && c != b'\r' {
            bad.push(b'?');
        } else {
            bad.push(c);
        }
    }
    let badpath = dir.join("bad.bia");
    std::fs::write(&badpath, &bad).unwrap();
    let out = dir.join("bad.pos");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .args(["post", "-p", "0", "-o"])
        .arg(&out)
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/07590920.05o"
        ))
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/07590920.05n"
        ))
        .arg(&badpath)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(
        r.status.success() && err.contains("bias sinex"),
        "mrtk post damaged file: status {:?} processing must continue + message. stderr: {err}",
        r.status
    );
    let _ = std::fs::remove_dir_all(&dir);
}
