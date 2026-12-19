//! utest parity: t_seleph_ssr — SSR-aware ephemeris selection: legacy message-type
//! restriction with iode >= 0, no fallback across types, PPP-B2b B-CNAV mode,
//! eph_prev fallback. assertions replicate the upstream test verbatim.

use mrtk_core::time::Gtime;
use mrtk_io::sig::satno;
use mrtk_io::NavSys;
use mrtk_nav::eph::{Eph, Nav};

fn t0() -> Gtime {
    mrtk_core::time::epoch2time(&[2026.0, 11.0, 8.0, 0.0, 0.0, 0.0])
}

fn mkeph(sat: i32, type_: i32, iode: i32, toe: Gtime, toes: f64, dttr: f64) -> Eph {
    Eph {
        sat,
        type_,
        iode,
        toe,
        toes,
        ttr: toe.timeadd(dttr),
        ..Default::default()
    }
}

fn ptr_eq(a: Option<&Eph>, b: &Eph) -> bool {
    a.map(|x| std::ptr::eq(x, b)).unwrap_or(false)
}

#[test]
fn golden_seleph_ssr_utest() {
    // test_gps_qzs — CNAV/CNV2 present but iode-matched selection takes LNAV only
    for (sys, prn) in [(NavSys::Gps, 5), (NavSys::Qzs, 194)] {
        let sat = satno(sys, prn);
        let toe = t0();
        let time = toe.timeadd(600.0);
        let eph = [
            mkeph(sat, 1, 0, toe, 0.0, -60.0), // CNAV, pseudo-IODE 0
            mkeph(sat, 2, 0, toe, 0.0, -30.0), // CNV2
            mkeph(sat, 0, 0, toe, 0.0, 0.0),   // LNAV, IODE 0
        ];
        let mut nav = Nav::default();
        nav.eph = eph.to_vec();
        assert!(
            ptr_eq(nav.seleph(time, sat, 0), &nav.eph[2]),
            "LNAV selected for sys prn {}",
            prn
        );

        // no LNAV: no fallback to CNAV/CNV2
        nav.eph = eph[..2].to_vec();
        assert!(nav.seleph(time, sat, 0).is_none(), "no CNAV fallback");
        assert!(
            nav.seleph(time, sat, -1).is_some(),
            "broadcast use unchanged"
        );
    }

    // test_bds
    {
        let toe = t0();
        let time = toe.timeadd(600.0);
        let toes = 345600.0; // toes % 2048 = 1536 = IODE 192 * 8
        let sat = satno(NavSys::Cmp, 28);
        let eph = [
            mkeph(sat, 4, 99, toe, toes, -60.0), // CNV3
            mkeph(sat, 2, 99, toe, toes, -50.0), // CNV1
            mkeph(sat, 3, 99, toe, toes, -40.0), // CNV2
            mkeph(sat, 0, 1, toe, toes, 0.0),    // D1
        ];
        let mut nav = Nav::default();
        nav.eph = eph.to_vec();
        assert_eq!(nav.getseleph(4), 0);
        assert!(
            ptr_eq(nav.seleph(time, sat, 192), &nav.eph[3]),
            "D1 selected for iode 192"
        );

        // no D1: no fallback to CNV1-3
        nav.eph = eph[..3].to_vec();
        assert!(nav.seleph(time, sat, 192).is_none(), "no CNV fallback");

        // PPP-B2b (sel=1) still matches the B-CNAV records by their IODE — eph[1] is
        // the first CNV1/CNV2-type record scanned
        nav.eph = eph.to_vec();
        nav.setseleph(4, 1);
        assert!(
            ptr_eq(nav.seleph(time, sat, 99), &nav.eph[1]),
            "PPP-B2b CNV1 selected"
        );
    }

    // test_eph_prev — previous ephemeris fallback under the same type rules
    {
        let toe = t0();
        let time = toe.timeadd(600.0);
        let toes = 345600.0;
        let g05 = satno(NavSys::Gps, 5);
        let c28 = satno(NavSys::Cmp, 28);
        let cur = [
            mkeph(g05, 0, 7, toe, 0.0, 0.0),
            mkeph(c28, 0, 1, toe, toes + 3600.0, 0.0),
        ];
        let mut nav = Nav::default();
        nav.eph = cur.to_vec();
        nav.eph_prev = vec![Eph::default(); 2 * 221];

        nav.eph_prev[(g05 - 1) as usize] = mkeph(g05, 1, 0, toe, 0.0, 0.0); // CNAV
        assert!(
            nav.seleph(time, g05, 0).is_none(),
            "eph_prev CNAV not used for SSR"
        );
        nav.eph_prev[(g05 - 1) as usize].type_ = 0; // LNAV
        assert!(
            ptr_eq(nav.seleph(time, g05, 0), &nav.eph_prev[(g05 - 1) as usize]),
            "eph_prev LNAV fallback"
        );

        nav.eph_prev[(c28 - 1) as usize] = mkeph(c28, 4, 99, toe, toes, 0.0); // CNV3
        assert!(
            nav.seleph(time, c28, 192).is_none(),
            "eph_prev CNV3 not used"
        );
        nav.eph_prev[(c28 - 1) as usize].type_ = 0; // D1
                                                    // note: type 0 passes ssr_navtype but the iode path is the toes-derived one;
                                                    // toes=345600 matches iode 192 as in test_bds
        assert!(
            ptr_eq(
                nav.seleph(time, c28, 192),
                &nav.eph_prev[(c28 - 1) as usize]
            ),
            "eph_prev D1 fallback"
        );
    }
}
