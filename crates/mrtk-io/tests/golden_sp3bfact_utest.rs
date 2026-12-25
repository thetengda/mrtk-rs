//! fidelity: mrtk_peph.c readsp3 — `%f` base factors and time system are
//! function-call state across wildcard files; only the first nonzero `%f` wins.
use mrtk_io::sp3::read_sp3_pattern;

fn prow(x: f64) -> String {
    format!(
        "PG04{x:14.6}{y:14.6}{z:14.6}{clk:14.6}  9  9  7 126\n",
        x = x,
        y = 2000.0,
        z = 3000.0,
        clk = 1.0
    )
}

fn file(base: f64, minute: i32, x: f64) -> String {
    format!(
        "#cP2010  7  1  0  0  0.00000000       1 ORBIT IGS05 HLM  IGS\n\
+    1   G04  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0\n\
%f       {base:.1}         1.3\n*  2010  7  1  0 {minute:02}  0.00000000\n{}EOF\n",
        prow(x)
    )
}

#[test]
fn sp3_wildcard_first_bfact_wins_like_b9bf() {
    let dir = std::env::temp_dir().join(format!("mrtk_sp3bfact_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.sp3"), file(1.2, 0, 1000.0)).unwrap();
    std::fs::write(dir.join("b.sp3"), file(2.0, 15, 1100.0)).unwrap();
    let rows = read_sp3_pattern(&format!("{}/*.sp3", dir.display()), 0);
    assert_eq!(rows.len(), 2);
    let expected = 1.2f64.powi(9) * 1e-3;
    for row in &rows {
        assert!(
            (f64::from(row.std[0]) - expected).abs() < 1e-9,
            "first-file bfact must persist: got {} want {}",
            row.std[0],
            expected
        );
    }
    assert!(rows[1].pos[0] > rows[0].pos[0]);
    let _ = std::fs::remove_dir_all(dir);
}
