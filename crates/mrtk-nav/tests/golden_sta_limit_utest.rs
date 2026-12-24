//! Internal station-limit regression lane: readbsnx keeps exactly MAXSTA
//! stations and reports the number of unique discarded station names on
//! stderr; at the limit nothing is dropped and nothing is printed. Audit
//! correction (2026-12-24): referenced utest_sta_limit.c is absent in current
//! upstream MRTKLIB, so this is not official golden coverage.

use mrtk_nav::bias_sinex::{readbsnx, with_biass, MAXSTA, NS2M};

fn write_record(lines: &mut String, sta: &str) {
    let mut line = vec![b' '; 103];
    line[1..5].copy_from_slice(b"OSB ");
    line[11..14].copy_from_slice(b"G01");
    let sta9 = format!("{sta:<9}");
    line[15..24].copy_from_slice(sta9.as_bytes());
    line[25..28].copy_from_slice(b"C1C");
    line[35..49].copy_from_slice(b"2026:021:00000");
    line[50..64].copy_from_slice(b"2026:022:00000");
    line[65..67].copy_from_slice(b"ns");
    line[70..91].copy_from_slice(b"              -6.1961");
    lines.push_str(&String::from_utf8(line).unwrap());
    lines.push('\n');
}

fn write_bias_file(dir: &std::path::Path, overflow: bool) -> std::path::PathBuf {
    let path = dir.join("bias.bia");
    let mut text = String::new();
    text.push_str("%=BIA 1.00 COD 2026:021:00000 COD 2026:021:00000 2026:022:00000 R 00000000\n");
    text.push_str("+BIAS/SOLUTION\n");
    for i in 0..MAXSTA {
        write_record(&mut text, &format!("S{i:08}"));
    }
    if overflow {
        write_record(&mut text, &format!("S{:08}", MAXSTA));
        write_record(&mut text, &format!("S{:08}", MAXSTA));
        write_record(&mut text, &format!("S{:08}", MAXSTA + 1));
    }
    text.push_str("-BIAS/SOLUTION\n%=ENDBIA\n");
    std::fs::write(&path, text).unwrap();
    path
}

fn check_kept(n: i32) -> Result<(), String> {
    let expect = -6.1961 * NS2M;
    with_biass(|s| {
        if n != MAXSTA as i32 || s.nsta != MAXSTA {
            return Err(format!(
                "storage: n={n} nsta={} (expected {MAXSTA})",
                s.nsta
            ));
        }
        for i in 0..MAXSTA {
            let want = format!("S{i:08}");
            if s.sta_name[i] != want {
                return Err(format!("station {i} = {}", s.sta_name[i]));
            }
        }
        if s.satcb[0][0].len() != 1 {
            return Err(format!("station 0 records: {}", s.satcb[0][0].len()));
        }
        let b = s.satcb[0][0][0];
        if (b.val - expect).abs() > 1e-6 {
            return Err(format!(
                "station 0 value {:.6} (expected {:.6})",
                b.val, expect
            ));
        }
        Ok(())
    })
}

fn scenario(overflow: bool) -> i32 {
    let dir = std::env::temp_dir().join(format!(
        "utest_sta_limit_{}_{}",
        std::process::id(),
        overflow
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = write_bias_file(&dir, overflow);
    let n = readbsnx(path.to_str().unwrap());
    let rc = check_kept(n);
    std::fs::remove_dir_all(&dir).ok();
    match rc {
        Ok(()) => 0,
        Err(e) => {
            println!("FAIL {e}");
            1
        }
    }
}

#[test]
fn golden_sta_limit() {
    /* storage semantics run in-process; the stderr warning is validated in a
    child re-exec of this test binary, mirroring the upstream fork lane */
    for overflow in [false, true] {
        assert_eq!(scenario(overflow), 0, "scenario overflow={overflow}");
    }
    /* child lane: capture stderr of a re-exec */
    let exe = std::env::current_exe().unwrap();
    for (overflow, expect) in [
        (true, Some("warning : 2 stations discarded")),
        (false, None),
    ] {
        let out = std::process::Command::new(&exe)
            .env("STA_LIMIT_CHILD", if overflow { "1" } else { "0" })
            .arg("sta_limit_child_lane")
            .arg("--nocapture")
            .output()
            .unwrap();
        let errtext = String::from_utf8_lossy(&out.stderr).to_string();
        match expect {
            Some(want) => assert!(
                errtext.contains(want),
                "message: {errtext:?} (expected {want:?})"
            ),
            None => {
                let warnlines: Vec<&str> = errtext
                    .lines()
                    .filter(|l| l.starts_with("warning"))
                    .collect();
                assert!(warnlines.is_empty(), "unexpected message: {errtext:?}");
            }
        }
    }
}

#[test]
fn sta_limit_child_lane() {
    if let Ok(v) = std::env::var("STA_LIMIT_CHILD") {
        let dir =
            std::env::temp_dir().join(format!("utest_sta_limit_child_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_bias_file(&dir, v == "1");
        readbsnx(path.to_str().unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }
}
