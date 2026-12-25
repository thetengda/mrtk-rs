//! fidelity: tests/utest/t_ionex.c utest1 parse-count slice. `iontec`
//! interpolation/error-path coverage lives in golden_iontec_utest.rs; DCB aux
//! data and wildcard input expansion remain unported.
use mrtk_io::ionex::read_ionex;
use std::path::Path;

#[test]
fn ionex_epoch_counts() {
    // upstream: igrg3380.10i yields 13 tec maps
    let tec =
        read_ionex(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/igrg3380.10i")).unwrap();
    assert_eq!(tec.len(), 13, "tec map count");
    // sanity: grid dimensions and nonzero data
    let t = &tec[0];
    assert!(t.ndata[0] > 0 && t.ndata[1] > 0);
    assert!(t.data.iter().any(|v| *v != 0.0), "tec values present");
}
