//! fidelity: mrtk_fcb.c readfcbf — cycle biases expand over the fixed
//! per-system tracking-mode table and convert to metres with band frequency.
use mrtk_io::fcb::{read_fcb_str, udfcb_sat};

const TEXT: &str = concat!(
    "# comment\n",
    "2010/07/01 00:00:00 2010/07/02 00:00:00 G01 0.1 0.01 0.2 0.02 0.3 0.03\n",
    "2010/07/01 00:00:00 2010/07/02 00:00:00 E11 -0.1 0.011 -0.2 0.021 -0.3 0.031\n",
    "2010/07/01 00:00:00 2010/07/02 00:00:00 J01 0.4 0.04 0.5 0.05 0.6 0.06\n",
    "2010/07/01 00:00:00 2010/07/02 00:00:00 C19 0.7 0.07 0.8 0.08 0.9 0.09\n",
    "bad row\n",
    "2010/07/01 00:00:00 2010/07/02 00:00:00 R01 1.0 0.1 1.0 0.1 1.0 0.1\n",
);

#[test]
fn fcb_expansion_matches_b9bf_oracle() {
    let rows = read_fcb_str(TEXT);
    assert_eq!(
        rows.len(),
        45,
        "17 GPS + 6 GAL + 10 QZS + 12 CMP; unsupported GLO skipped"
    );
    let counts = |sat: i32| rows.iter().filter(|r| r.sat == sat).count();
    assert_eq!(counts(1), 17);
    assert_eq!(counts(70), 6);
    assert_eq!(counts(96), 10);
    assert_eq!(counts(124), 12);
    let g = rows
        .iter()
        .find(|r| r.sat == 1 && r.bia.code[0] == 1)
        .unwrap();
    assert!(
        (g.bia.val - 1.902936727983649e-2).abs() < 2e-12,
        "G01 L1C {}",
        g.bia.val
    );
    let g2 = rows
        .iter()
        .find(|r| r.sat == 1 && r.bia.code[0] == 14)
        .unwrap();
    assert!(
        (g2.bia.val - 4.884204268491366e-2).abs() < 2e-12,
        "G01 L2C {}",
        g2.bia.val
    );
    let g5 = rows
        .iter()
        .find(|r| r.sat == 1 && r.bia.code[0] == 24)
        .unwrap();
    assert!(
        (g5.bia.val - 7.644841463725616e-2).abs() < 2e-12,
        "G01 L5I {}",
        g5.bia.val
    );
    let e = rows
        .iter()
        .find(|r| r.sat == 70 && r.bia.code[0] == 1)
        .unwrap();
    assert!(
        (e.bia.val + 1.902936727983649e-2).abs() < 2e-12,
        "E11 L1C {}",
        e.bia.val
    );
    let j = rows
        .iter()
        .find(|r| r.sat == 96 && r.bia.code[0] == 1)
        .unwrap();
    assert!(
        (j.bia.val - 7.611746911934596e-2).abs() < 2e-12,
        "J01 L1C {}",
        j.bia.val
    );
    let c = rows
        .iter()
        .find(|r| r.sat == 124 && r.bia.code[0] == 2)
        .unwrap();
    assert!(
        (c.bia.val - 1.332055709588554e-1).abs() < 2e-12,
        "C19 L1P {}",
        c.bia.val
    );
}

#[test]
fn fcb_wildcard_appends_in_expath_order() {
    let dir = std::env::temp_dir().join(format!("mrtk_fcb_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let row = |sat: &str| {
        format!("2010/07/01 00:00:00 2010/07/02 00:00:00 {sat} 0.1 0.01 0.2 0.02 0.3 0.03\n")
    };
    std::fs::write(dir.join("b.fcb"), row("G02")).unwrap();
    std::fs::write(dir.join("a.fcb"), row("G01")).unwrap();
    let rows = mrtk_io::fcb::read_fcb_pattern(&format!("{}/*.fcb", dir.display()));
    assert_eq!(rows.len(), 34);
    assert_eq!(rows[0].sat, 1, "alphabetical expath order puts a.fcb first");
    assert_eq!(rows[17].sat, 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn fcb_scanf_minimum_conversion_matches_b9bf_oracle() {
    let text = concat!(
        "2010/07/01 00:00:00 2010/07/02 00:00:00 G02 0.1 0.01 0.2 0.02\n",
        "2010/07/01 00:00:00 2010/07/02 00:00:00 G03 0.1 0.01 0.2\n",
        "2010/07/01 00:00:00 2010/07/02 00:00:00 G04 0.1 0.01 0.2 0.02 bad 0.03\n",
    );
    let rows = read_fcb_str(text);
    assert_eq!(
        rows.len(),
        34,
        "G02 and G04 accepted, G03 below 17 conversions skipped"
    );
    assert_eq!(rows.iter().filter(|r| r.sat == 2).count(), 17);
    assert_eq!(rows.iter().filter(|r| r.sat == 3).count(), 0);
    assert_eq!(rows.iter().filter(|r| r.sat == 4).count(), 17);
    let g4l5 = rows
        .iter()
        .find(|r| r.sat == 4 && r.bia.code[0] == 24)
        .unwrap();
    assert_eq!(
        g4l5.bia.val, 0.0,
        "unconverted L5 fields remain zero upstream"
    );
}

#[test]
fn udfcb_sat_window_and_mode_match_b9bf_oracle() {
    let rows = read_fcb_str(TEXT);
    let noon = mrtk_core::time::epoch2time(&[2010.0, 7.0, 1.0, 12.0, 0.0, 0.0]);
    let after = mrtk_core::time::epoch2time(&[2010.0, 7.0, 3.0, 0.0, 0.0, 0.0]);
    let cur = mrtk_io::fcb::udfcb_sat(&rows, noon, 0);
    assert_eq!(cur.ret, 45);
    assert_eq!(cur.vspb[0][0], 1);
    assert!((cur.spb[0][0] - 1.902936727983649e-2).abs() < 2e-12);
    assert_eq!(udfcb_sat(&rows, after, 0).ret, 0);
    assert_eq!(mrtk_io::fcb::udfcb_sat(&rows, after, 1).ret, 45);
}
