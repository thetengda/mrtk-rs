//! utest parity: t_rinex4 — RINEX 4.00 CNAV parsing: type counts, GPS CNAV field
//! sanity, BDS CNV1/2/3 week+IODE rules, QZSS CNV2 fields. assertions verbatim.

use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::NavSys;
use mrtk_nav::satpos::satsys;
use std::path::Path;

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/rinex4/BRD400DLR_S_20260680000_01D_MN.rnx")
}

#[test]
fn golden_rinex4_counts_and_fields() {
    let nav = read_rinex_nav(&fixture()).expect("parse rinex4");
    let (
        mut n_gps_lnav,
        mut n_gps_cnav,
        mut n_qzs_cnv2,
        mut n_bds_cnv1,
        mut n_bds_cnv2,
        mut n_bds_cnv3,
    ) = (0, 0, 0, 0, 0, 0);
    for e in &nav.eph {
        let (sys, _) = satsys(e.sat);
        match sys {
            NavSys::Gps => {
                if e.type_ == 0 {
                    n_gps_lnav += 1;
                } else if e.type_ == 1 {
                    n_gps_cnav += 1;
                }
            }
            NavSys::Qzs => {
                if e.type_ == 2 {
                    n_qzs_cnv2 += 1;
                }
            }
            NavSys::Cmp => match e.type_ {
                2 => n_bds_cnv1 += 1,
                3 => n_bds_cnv2 += 1,
                4 => n_bds_cnv3 += 1,
                _ => {}
            },
            _ => {}
        }
    }
    assert!(n_gps_lnav > 0, "GPS LNAV records present");
    assert!(n_gps_cnav > 0, "GPS CNAV records present");
    assert!(n_qzs_cnv2 > 0, "QZS CNV2 records present");
    assert!(n_bds_cnv1 > 0, "BDS CNV1 records present");
    assert!(n_bds_cnv2 > 0, "BDS CNV2 records present");
    assert!(n_bds_cnv3 > 0, "BDS CNV3 records present");

    // GPS CNAV field sanity
    let mut found = 0;
    for e in &nav.eph {
        let (sys, _) = satsys(e.sat);
        if sys != NavSys::Gps || e.type_ != 1 {
            continue;
        }
        assert!(e.week > 2000, "reasonable GPS week");
        assert!(e.toes >= 0.0 && e.toes < 604800.0);
        assert!(e.a > 2.0e7, "semi-major axis > 20000 km");
        assert!(e.e >= 0.0 && e.e < 0.1);
        // pseudo-IODE derived from toes for uniqeph dedup
        assert_eq!(e.iode, (e.toes as i32 / 300) % 256);
        assert_eq!(e.iodc, e.iode);
        found += 1;
    }
    assert!(found > 0, "GPS CNAV records checked");

    // BDS CNAV week and IODE
    let (mut cnv1_ok, mut cnv2_ok, mut cnv3_ok) = (0, 0, 0);
    for e in &nav.eph {
        let (sys, _) = satsys(e.sat);
        if sys != NavSys::Cmp {
            continue;
        }
        if e.type_ == 2 {
            // CNAV-1: explicit IODE
            assert!(e.week > 800, "BDT week > 800 (2024+)");
            assert!(e.toes >= 0.0 && e.toes < 604800.0);
            assert!(e.a > 2.0e7);
            cnv1_ok += 1;
        } else if e.type_ == 3 {
            assert!(e.week > 800);
            assert!(e.a > 2.0e7);
            cnv2_ok += 1;
        } else if e.type_ == 4 {
            assert!(e.week > 800);
            assert!(e.a > 2.0e7);
            // pseudo-IODE derived from toes (CNV3 has no IODE field)
            assert_eq!(e.iode, (e.toes as i32 / 300) % 256);
            cnv3_ok += 1;
        }
    }
    assert!(
        cnv1_ok > 0 && cnv2_ok > 0 && cnv3_ok > 0,
        "BDS CNV1/2/3 all checked"
    );

    // QZSS CNV2 fields
    let mut qfound = 0;
    for e in &nav.eph {
        let (sys, _) = satsys(e.sat);
        if sys != NavSys::Qzs || e.type_ != 2 {
            continue;
        }
        assert!(e.week > 2000, "GPS week");
        assert!(e.a > 2.0e7);
        assert!(e.toes >= 0.0 && e.toes < 604800.0);
        qfound += 1;
    }
    assert!(qfound > 0, "QZS CNV2 records checked");
}
