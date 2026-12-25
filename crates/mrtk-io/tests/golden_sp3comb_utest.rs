//! fidelity: mrtk_peph.c readsp3/combpeph — wildcard files are read in expath
//! order and overlapping same-time satellite rows from later files replace earlier ones.
use mrtk_io::sp3::{read_sp3, read_sp3_pattern};
use mrtk_nav::peph::peph2pos;

fn write_pair() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mrtk_sp3comb_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/igs15904.sp3");
    let text = std::fs::read_to_string(&src).unwrap();
    std::fs::write(dir.join("a.sp3"), &text).unwrap();
    std::fs::write(
        dir.join("b.sp3"),
        text.replacen("PG04  -8564.044770", "PG04  -8563.044770", 1),
    )
    .unwrap();
    dir
}

#[test]
fn sp3_wildcard_combines_like_b9bf() {
    let dir = write_pair();
    let rows = read_sp3_pattern(&format!("{}/*.sp3", dir.display()), 0);
    assert_eq!(rows.len(), 3072);
    let mut sat4: Vec<_> = rows.iter().copied().filter(|p| p.sat == 4).collect();
    sat4.sort_by_key(|p| (p.time.sec, (p.time.frac * 1e9) as i64));
    let (rs, ..) = peph2pos(sat4[0].time, &sat4, None).unwrap();
    assert!(
        (rs[0] + 8.56304477e6).abs() < 1e-5,
        "later b.sp3 row must override: {}",
        rs[0]
    );
    let rows4 = read_sp3_pattern(&format!("{}/*.sp3", dir.display()), 4);
    assert_eq!(rows4.len(), 6144, "opt=4 retains duplicate epochs upstream");
    let direct = read_sp3(&dir.join("a.sp3")).unwrap();
    assert_eq!(direct.len(), 3072);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sp3_combine_skips_zero_later_row_like_b9bf() {
    let dir = std::env::temp_dir().join(format!("mrtk_sp3comb_zero_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/igs15904.sp3");
    let text = std::fs::read_to_string(&src).unwrap();
    std::fs::write(dir.join("a.sp3"), &text).unwrap();
    let mut first = true;
    let zeroed = text
        .lines()
        .map(|line| {
            if first && line.starts_with("PG04") {
                first = false;
                format!(
                    "PG04{:14.6}{:14.6}{:14.6}{:14.6}{}",
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    &line[60..]
                )
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    std::fs::write(dir.join("b.sp3"), zeroed).unwrap();
    let rows = read_sp3_pattern(&format!("{}/*.sp3", dir.display()), 0);
    let row = rows
        .iter()
        .filter(|row| row.sat == 4)
        .min_by_key(|row| row.time.sec)
        .unwrap();
    assert!(
        (row.pos[0] + 8.56404477e6).abs() < 1e-5,
        "zero later row must not erase earlier valid row: {}",
        row.pos[0]
    );
    assert!((row.clock.unwrap() - 115.249518e-6).abs() < 1e-15);
    let _ = std::fs::remove_dir_all(dir);
}
