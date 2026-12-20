//! fidelity: utest_cssr2rtcm3_sched.c — epoch quantization: no catch-up, no
//! duplicates, interval-grid flooring, week rollover, non-default intervals

use mrtk_core::time::Gtime;
use mrtk_rtcm::c2r::{c2r_next_epoch, time2gpst_pub};

const WEEK: i32 = 2441;

fn t_gps(week: i32, tow: f64) -> Gtime {
    Gtime::gpst(week, tow)
}

fn next(pvt: f64, iv: f64, last: &mut Gtime) -> f64 {
    let mut t = Gtime::default();
    if !c2r_next_epoch(t_gps(WEEK, pvt), iv, *last, &mut t) {
        return -1.0;
    }
    *last = t;
    time2gpst_pub(t).0
}

#[test]
fn golden_cssr2rtcm3_sched() {
    let mut last = Gtime::default();
    /* (1) 1 Hz */
    assert_eq!(
        next(504300.0, 1.0, &mut last),
        504300.0,
        "first PVT gives its own epoch"
    );
    assert_eq!(next(504301.0, 1.0, &mut last), 504301.0, "next epoch");
    /* (2) gaps: latest epoch, no catch-up */
    assert_eq!(next(504304.0, 1.0, &mut last), 504304.0, "3s gap");
    assert_eq!(next(504305.0, 1.0, &mut last), 504305.0, "1 Hz again");
    assert_eq!(next(504330.0, 1.0, &mut last), 504330.0, "25s gap");
    /* (3) duplicate / backward */
    assert_eq!(next(504330.0, 1.0, &mut last), -1.0, "duplicate: no epoch");
    /* backward: recompute against unchanged last — use raw call since the
    helper only rewinds on success */
    let mut t = Gtime::default();
    assert!(
        !c2r_next_epoch(t_gps(WEEK, 504329.0), 1.0, last, &mut t),
        "backward: no epoch"
    );
    assert_eq!(time2gpst_pub(last).0, 504330.0, "last unchanged");
    assert_eq!(next(504331.0, 1.0, &mut last), 504331.0, "forward again");
    /* (4) rounding */
    assert_eq!(
        next(504332.4, 1.0, &mut last),
        504332.0,
        "fractional: start of interval"
    );
    let mut t = Gtime::default();
    assert!(
        !c2r_next_epoch(t_gps(WEEK, 504332.9), 1.0, last, &mut t),
        "same interval: no epoch"
    );
    assert_eq!(
        next(504333.0 - 1e-8, 1.0, &mut last),
        504333.0,
        "just below boundary counts as boundary"
    );
    /* (5) week rollover */
    let mut last = t_gps(WEEK, 604799.0);
    let mut t = Gtime::default();
    assert!(
        c2r_next_epoch(t_gps(WEEK + 1, 0.0), 1.0, last, &mut t),
        "week rollover: epoch given"
    );
    let (tow, week) = time2gpst_pub(t);
    assert!(
        week == WEEK + 1 && tow == 0.0,
        "week rollover: tow 0 next week"
    );
    assert_eq!(t.timediff(&last), 1.0, "one second after last epoch");
    /* (6) non-default intervals */
    let mut last = Gtime::default();
    assert_eq!(
        next(504303.0, 5.0, &mut last),
        504300.0,
        "-t 5: 504303 -> 504300"
    );
    let mut t = Gtime::default();
    assert!(
        !c2r_next_epoch(t_gps(WEEK, 504304.0), 5.0, last, &mut t),
        "-t 5: same interval"
    );
    assert_eq!(
        next(504305.0, 5.0, &mut last),
        504305.0,
        "-t 5: next interval"
    );
    assert_eq!(
        next(504322.0, 5.0, &mut last),
        504320.0,
        "-t 5: after gap latest interval"
    );
    let mut last = Gtime::default();
    assert_eq!(
        next(504300.2, 0.5, &mut last),
        504300.0,
        "-t 0.5: 504300.2 -> 504300.0"
    );
    assert_eq!(
        next(504300.7, 0.5, &mut last),
        504300.5,
        "-t 0.5: 504300.7 -> 504300.5"
    );
}
