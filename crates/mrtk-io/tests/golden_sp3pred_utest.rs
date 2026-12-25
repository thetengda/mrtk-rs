//! fidelity: mrtk_peph.c readsp3b opt bits — predicted-orbit/clock flags gate
//! individual fields, and epochs whose rows are all invalid are not added.
use mrtk_io::sp3::read_sp3_str_opt;

fn prow(x: f64, clk: f64, pred: bool) -> String {
    let base = format!(
        "PG04{x:14.6}{y:14.6}{z:14.6}{clk:14.6}  9  9  7 126",
        x = x,
        y = 2000.0,
        z = 3000.0,
        clk = clk
    );
    let mut chars: Vec<u8> = format!("{:<80}", base).into_bytes();
    if pred {
        chars[75] = b'P';
        chars[79] = b'P';
    }
    String::from_utf8(chars).unwrap() + "\n"
}

fn text() -> String {
    let header = "#cP2010  7  1  0  0  0.00000000      96 ORBIT IGS05 HLM  IGS\n\
## 1590 345600.00000000   900.00000000 55378 0.0000000000000\n\
+    1   G04  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0\n";
    format!(
        "{}*  2010  7  1  0  0  0.00000000\n{}*  2010  7  1  0 15  0.00000000\n{}EOF\n",
        header,
        prow(1000.0, 1.0, false),
        prow(1100.0, 2.0, true)
    )
}

#[test]
fn sp3_prediction_options_match_b9bf_oracle() {
    let all = read_sp3_str_opt(&text(), 0).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].pos[0], 1_100_000.0);
    let observed = read_sp3_str_opt(&text(), 1).unwrap();
    assert_eq!(
        observed.len(),
        1,
        "predicted-only epoch is invalid and dropped"
    );
    assert_eq!(observed[0].pos[0], 1_000_000.0);
    let predicted = read_sp3_str_opt(&text(), 2).unwrap();
    assert_eq!(
        predicted.len(),
        1,
        "observed-only epoch is invalid and dropped"
    );
    assert_eq!(predicted[0].pos[0], 1_100_000.0);
    assert_eq!(predicted[0].clock, Some(2e-6));
}

fn vrow(prn: i32, x: f64, clk: f64) -> String {
    format!(
        "VG{prn:02}{x:14.6}{y:14.6}{z:14.6}{clk:14.6}  9  9  7 126
",
        prn = prn,
        x = x,
        y = 20.0,
        z = 30.0,
        clk = clk
    )
}

#[test]
fn sp3_prediction_options_filter_velocity_like_b9bf() {
    /* upstream oracle: type-V/ns=2, predicted G04 then observed G05; opt=1
    retains the epoch for G05 but leaves the G04 velocity hole zero as well. */
    let header = "#cV2010  7  1  0  0  0.00000000       2 ORBIT IGS05 HLM  IGS
## 1590 345600.00000000   900.00000000 55378 0.0000000000000
+    2   G04G05  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0
";
    let text = format!(
        "{}*  2010  7  1  0  0  0.00000000
{}{}{}{}EOF
",
        header,
        prow(1000.0, 1.0, true).replacen("PG04", "PG04", 1),
        vrow(4, 10.0, 4.0),
        prow(1100.0, 2.0, false).replacen("PG04", "PG05", 1),
        vrow(5, 11.0, 5.0)
    );
    let rows = read_sp3_str_opt(&text, 1).unwrap();
    let g04 = rows.iter().find(|row| row.sat == 4).unwrap();
    let g05 = rows.iter().find(|row| row.sat == 5).unwrap();
    assert_eq!(g04.pos[0], 0.0);
    assert!(g04.vel.iter().all(|v| *v == 0.0));
    assert_eq!(g05.pos[0], 1_100_000.0);
    assert!((g05.vel[0] - 1.1).abs() < 1e-15);
}
