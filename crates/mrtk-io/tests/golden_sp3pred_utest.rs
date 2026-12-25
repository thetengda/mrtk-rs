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
    format!(
        "*  2010  7  1  0  0  0.00000000\n{}*  2010  7  1  0 15  0.00000000\n{}EOF\n",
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
