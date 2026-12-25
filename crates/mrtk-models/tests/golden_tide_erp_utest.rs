//! fidelity: mrtk_tides.c tidedisp ERP lookup path. Oracle generated upstream.
//! The null-ERP comparison is one second later to avoid upstream eci2ecef
//! time-only cache contamination; that cache defect is documented in ledger.
use mrtk_core::time::epoch2time;
use mrtk_io::erp::{geterp, readerp};
use mrtk_models::tides::tidedisp_erp;

fn c_e15(v: f64) -> String {
    let s = format!("{v:.15e}");
    let (mantissa, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    format!(
        "{}e{}{:02}",
        mantissa,
        if exp < 0 { "-" } else { "+" },
        exp.abs()
    )
}

#[test]
fn tidedisp_erp_matches_b9bf_oracle() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let erp = readerp(&root.join("test_synthetic.erp")).unwrap();
    let oracle = std::fs::read_to_string(root.join("tide_erp_b9bf_oracle.txt")).unwrap();
    let rr = [3950000.0, 335000.0, 4950000.0];
    let tutc = epoch2time(&[2016.0, 1.0, 5.0, 0.0, 0.0, 0.0]);
    let mut lines = String::new();
    for opt in [1, 7] {
        let dr = tidedisp_erp(tutc, &rr, opt, Some(&erp), None);
        lines.push_str(&format!(
            "opt={opt} erp dr={} {} {}\n",
            c_e15(dr[0]),
            c_e15(dr[1]),
            c_e15(dr[2])
        ));
    }
    for opt in [1, 7] {
        let dr = tidedisp_erp(tutc.timeadd(1.0), &rr, opt, None, None);
        lines.push_str(&format!(
            "opt={opt} zero dr={} {} {}\n",
            c_e15(dr[0]),
            c_e15(dr[1]),
            c_e15(dr[2])
        ));
    }
    let v = geterp(&erp, tutc.utc2gpst()).unwrap();
    lines.push_str(&format!(
        "erpv stat=1 {} {} {} {}\n",
        c_e15(v[0]),
        c_e15(v[1]),
        c_e15(v[2]),
        c_e15(v[3])
    ));
    if lines != oracle {
        std::fs::write("/tmp/tide_erp_actual.txt", &lines).unwrap();
    }
    assert_eq!(lines, oracle);
}
