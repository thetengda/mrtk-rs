use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/ssr2obs")
}

fn normalize_program_date(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.contains("PGM / RUN BY / DATE") {
                let mut out = String::new();
                out.push_str(&line[..20]);
                out.push_str("<DATE-NORMALIZED>");
                out.push_str(&line[60..]);
                out
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn observation_values(line: &str) -> Vec<Option<f64>> {
    let mut out = Vec::new();
    let mut start = 3usize;
    while start + 14 <= line.len() {
        let text = line[start..start + 14].trim();
        out.push(text.parse::<f64>().ok());
        start += 16;
    }
    out
}

fn assert_near_byte_equal_oracle(actual: &str, reference: &str) {
    let actual = normalize_program_date(actual);
    let reference = normalize_program_date(reference);
    let a: Vec<&str> = actual.lines().collect();
    let b: Vec<&str> = reference.lines().collect();
    assert_eq!(a.len(), b.len(), "line count differs");
    let mut exact_body = 0usize;
    let mut total_body = 0usize;
    for (ix, (aa, bb)) in a.iter().zip(b.iter()).enumerate() {
        let body = matches!(aa.as_bytes().first(), Some(b'G' | b'E' | b'J'))
            && aa.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
        if !body {
            assert_eq!(aa, bb, "header/epoch line {} differs", ix + 1);
            continue;
        }
        total_body += 1;
        if aa == bb {
            exact_body += 1;
            continue;
        }
        assert_eq!(
            &aa[..3],
            &bb[..3],
            "satellite row order differs at line {}",
            ix + 1
        );
        let av = observation_values(aa);
        let bv = observation_values(bb);
        assert_eq!(
            av.len(),
            bv.len(),
            "observation width differs at line {}",
            ix + 1
        );
        for (av, bv) in av.iter().zip(bv.iter()) {
            match (av, bv) {
                (Some(av), Some(bv)) => assert!(
                    (av - bv).abs() <= 0.0011,
                    "numeric residual exceeds one display digit at line {}: {aa} vs {bb}",
                    ix + 1
                ),
                (None, None) => {}
                _ => panic!(
                    "blank observation layout differs at line {}: {aa} vs {bb}",
                    ix + 1
                ),
            }
        }
    }
    assert_eq!(total_body, 506, "upstream body row count");
    assert!(
        exact_body >= 503,
        "byte-equal body rows regressed: {exact_body}/{total_body}"
    );
}

#[test]
fn ssr2obs_first_epochs_match_upstream() {
    let root = fixture_dir();
    let dir = std::env::temp_dir().join(format!("mrtk_ssr2obs_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-ppprtk/tests/sept_2019239.nav"),
        dir.join("input.nav"),
    )
    .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-ppprtk/tests/2019239Q.l6"),
        dir.join("input.l6"),
    )
    .unwrap();
    let conf_template = std::fs::read_to_string(root.join("ssr2obs.toml.template")).unwrap();
    let conf = dir.join("ssr2obs.toml");
    std::fs::write(
        &conf,
        conf_template.replace("@D@", root.to_string_lossy().as_ref()),
    )
    .unwrap();
    let out = dir.join("out.obs");
    let r = Command::new(env!("CARGO_BIN_EXE_mrtk"))
        .current_dir(&dir)
        .arg("ssr2obs")
        .arg("-k")
        .arg(&conf)
        .arg("-ts")
        .arg("2019/08/27")
        .arg("16:00:00")
        .arg("-te")
        .arg("2019/08/27")
        .arg("16:01:00")
        .arg("-ti")
        .arg("1")
        .arg("-r")
        .arg("-o")
        .arg(&out)
        .arg("input.nav")
        .arg("input.l6")
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&r.stderr)
    );

    let reference = std::fs::read_to_string(root.join("ref_first46.obs")).unwrap();
    let actual = std::fs::read_to_string(&out).unwrap();
    assert_near_byte_equal_oracle(&actual, &reference);
    assert_eq!(
        actual.lines().filter(|line| line.starts_with('>')).count(),
        46,
        "upstream startup epoch count"
    );
}
