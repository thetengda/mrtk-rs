//! fidelity: mrtk_peph.c readsp3b fixed ns-row consumption — malformed and
//! extra physical rows are consumed/skipped exactly as upstream, not reparsed
//! as free-floating P/V records.
use mrtk_io::sp3::read_sp3_str;

fn header() -> &'static str {
    "#cP2010  7  1  0  0  0.00000000      96 ORBIT IGS05 HLM  IGS\n\
## 1590 345600.00000000   900.00000000 55378 0.0000000000000\n\
+    1   G04  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0  0\n\
%c G  cc GPS ccc cccc cccc cccc cccc ccccc ccccc ccccc ccccc\n\
%f  1.2500000  1.025000000  0.00000000000  0.000000000000000\n"
}

fn prow(x: f64, clk: f64) -> String {
    format!(
        "PG04{x:14.6}{y:14.6}{z:14.6}{clk:14.6}  9  9  7 126\n",
        x = x,
        y = 2000.0,
        z = 3000.0,
        clk = clk
    )
}

fn ep(minute: i32) -> String {
    format!("*  2010  7  1  0 {minute:2}  0.00000000\n")
}

#[test]
fn sp3_fixed_ns_consumption_matches_b9bf_oracle() {
    /* upstream oracle /tmp/check_sp3fixed:
    extra rows beyond ns are ignored, while malformed/missing rows consume
    the fixed per-epoch row budget and can swallow the next epoch line. */
    let extra = format!(
        "{}{}{}{}{}{}EOF\n",
        header(),
        ep(0),
        prow(1000.0, 1.0),
        ep(15),
        prow(1100.0, 2.0),
        prow(1200.0, 3.0)
    );
    let rows = read_sp3_str(&extra).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].pos[0], 1_100_000.0);

    let missing = format!(
        "{}{}{}{}{}EOF\n",
        header(),
        ep(0),
        prow(1000.0, 1.0),
        ep(15),
        ep(30) + &prow(1300.0, 4.0)
    );
    let rows = read_sp3_str(&missing).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].pos[0], 1_000_000.0);

    let malformed = format!(
        "{}{}{}{}malformed line counts as one row\n{}EOF\n",
        header(),
        ep(0),
        prow(1000.0, 1.0),
        ep(15),
        prow(1400.0, 5.0)
    );
    let rows = read_sp3_str(&malformed).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].pos[0], 1_000_000.0);
}
