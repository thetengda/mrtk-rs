//! fidelity: tests/utest/t_rinex2_qzs.c — RINEX2 nav PRN 93..99 maps to QZSS J193..J199.
//! replicates the upstream synthetic-file construction: first GPS record of 07590920.05n
//! rewritten with prns 93/97/98/99.
use mrtk_io::rinex2_nav::read_rinex2_nav;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;
use std::path::Path;

#[test]
fn qzs_prn_extension() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/07590920.05n");
    let text = std::fs::read_to_string(&src).unwrap();
    let mut lines = text.lines();
    let mut out = String::new();
    for line in lines.by_ref() {
        out.push_str(line);
        out.push('\n');
        if line.contains("END OF HEADER") {
            break;
        }
    }
    let rec: Vec<String> = lines.by_ref().take(8).map(|s| format!("{s}\n")).collect();
    assert_eq!(rec.len(), 8, "first record complete");
    let tmpdir = std::env::temp_dir().join("t_rinex2_qzs.nav");
    let mut body = out;
    for prn in [93, 97, 98, 99] {
        for (k, line) in rec.iter().enumerate() {
            if k == 0 {
                let mut l = line.clone();
                l.replace_range(0..2, &format!("{:02}", prn));
                body.push_str(&l);
            } else {
                body.push_str(line);
            }
        }
    }
    std::fs::write(&tmpdir, body).unwrap();
    let nav = read_rinex2_nav(&tmpdir).unwrap();
    assert_eq!(nav.eph.len(), 4, "4 ephemeris records");
    for (i, e) in nav.eph.iter().enumerate() {
        let (sys, prn) = satno2sysprn(e.sat).unwrap();
        let exp = [93, 97, 98, 99][i] + 100;
        assert!(
            sys == NavSys::Qzs && prn == exp,
            "rec {i}: sys {:?} prn {}",
            sys,
            prn
        );
    }
}
