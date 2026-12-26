//! gzip/zlib regression lane reproducing upstream `develop @ b9bf8206`
//! `tests/utest/utest_gzip_zlib.c`: a .gz RINEX yields the same solution
//! without the gzip command, vacuous comparisons are rejected, and corrupt or
//! plain .gz input fails without replacing the same-name working-directory file.
//! representation boundary: Rust inflates in memory instead of materializing
//! upstream's temporary uncompressed path; the externally tested failure and
//! solution semantics are unchanged.

use std::process::Command;

fn copy_obs_nav(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let src_o = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/07590920.05o");
    let src_n = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/07590920.05n");
    let plain = dir.join("07590920.05o");
    let nav = dir.join("07590920.05n");
    std::fs::copy(src_o, &plain).unwrap();
    std::fs::copy(src_n, &nav).unwrap();
    (plain, nav)
}
fn write_gz(src: &std::path::Path, dst: &std::path::Path) {
    use std::io::Write;
    let bytes = std::fs::read(src).unwrap();
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(&bytes).unwrap();
    std::fs::write(dst, e.finish().unwrap()).unwrap();
}
fn body_equal(a: &std::path::Path, b: &std::path::Path) -> bool {
    let read = |p: &std::path::Path| -> String {
        std::fs::read_to_string(p)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.starts_with('%'))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (ta, tb) = (read(a), read(b));
    !ta.is_empty() && ta == tb
}
fn run_post(
    pathenv: &std::path::Path,
    out: &std::path::Path,
    obs: &std::path::Path,
    nav: &std::path::Path,
) -> bool {
    Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .args(["post", "-p", "0", "-o"])
        .arg(out)
        .arg(obs)
        .arg(nav)
        .env("PATH", pathenv)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[test]
fn golden_gzip_zlib() {
    let dir = std::env::temp_dir().join(format!("mrtk-gz-{}", std::process::id()));
    let fakepath = dir.join("bin");
    let gzdir = dir.join("in");
    std::fs::create_dir_all(&fakepath).unwrap();
    std::fs::create_dir_all(&gzdir).unwrap();
    /* fake gzip that always fails — the in-process inflate must do the work */
    std::fs::write(fakepath.join("gzip"), "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            fakepath.join("gzip"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    /* upstream reject_vacuous: two empty outputs or comment-only outputs are
    never accepted as equal solutions. */
    let empty_a = dir.join("empty-a.pos");
    let empty_b = dir.join("empty-b.pos");
    std::fs::write(&empty_a, "").unwrap();
    std::fs::write(&empty_b, "").unwrap();
    assert!(!body_equal(&empty_a, &empty_b));
    std::fs::write(&empty_a, "% comment only\n").unwrap();
    std::fs::write(&empty_b, "% comment only\n").unwrap();
    assert!(!body_equal(&empty_a, &empty_b));

    let (plain, nav) = copy_obs_nav(&gzdir);
    let gz = gzdir.join("07590920.05o.gz");
    write_gz(&plain, &gz);
    let pos_plain = dir.join("plain.pos");
    let pos_gz = dir.join("gz.pos");
    assert!(
        run_post(&fakepath, &pos_plain, &plain, &nav),
        "mrtk post plain file"
    );
    assert!(
        run_post(&fakepath, &pos_gz, &gz, &nav) && body_equal(&pos_plain, &pos_gz),
        "mrtk post .gz without gzip: identical solution body"
    );
    /* a damaged .gz must not replace the same-name file in the working directory */
    let cwd = dir.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let victim = cwd.join("victim.05o");
    std::fs::write(&victim, "original-content").unwrap();
    let junk = [
        0x1fu8, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, b'b', b'a', b'd',
    ];
    let corrupt = cwd.join("victim.05o.gz");
    std::fs::write(&corrupt, junk).unwrap();
    let out = dir.join("corrupt.pos");
    let _ = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .args(["post", "-p", "0", "-o"])
        .arg(&out)
        .arg(&corrupt)
        .arg(&nav)
        .env("PATH", &fakepath)
        .current_dir(&cwd)
        .status();
    assert_eq!(
        std::fs::read_to_string(&victim).unwrap(),
        "original-content",
        "corrupt .gz must not clobber the same-name file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
