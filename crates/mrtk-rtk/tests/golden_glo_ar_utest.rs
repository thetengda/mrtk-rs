//! golden: utest_rtk_glo_ar — integer-search candidates under glonass_ar off/on
//! (upstream #561). ddidx must not form GLONASS DD pairs with GLO_ARMODE_OFF even
//! though manage_amb passes glo=1; with GLO_ARMODE_ON it must. GLO-only + off
//! aborts the search before lambda() with -1 and nb_ar=0.
use mrtk_rtk::rtk::{ddidx_entry, ib, resamb_lambda_entry, Rtk, RtkOptions, MAXSAT, NR};

fn add_sat(rtk: &mut Rtk, sys: u8, slot: i32) {
    // v1 MAXSAT=32 — constellation membership lives in ssat.sys (test_sys exact-match),
    // so GLONASS test satellites occupy free slots; pairing logic keys on sys only
    rtk.x[ib(slot, 0)] = 1.0;
    let s = &mut rtk.ssat[(slot - 1) as usize];
    s.sys = sys;
    s.vsat[0] = 1;
    s.lock[0] = 10;
    s.azel[1] = 45.0f64.to_radians();
}

fn make_rtk(glomodear: i32, with_gps: bool) -> Rtk {
    let mut opt = RtkOptions::default();
    opt.glomodear = glomodear;
    opt.elmaskar = 15.0f64.to_radians();
    let mut rtk = Rtk::new([0.0; 3], opt);
    if with_gps {
        for slot in 1..=4 {
            add_sat(&mut rtk, 1, slot);
        }
    }
    for slot in 5..=7 {
        add_sat(&mut rtk, 4, slot);
    }
    rtk
}

fn pairs_of(rtk: &Rtk, ix: &[(usize, usize)], sys: u8) -> usize {
    ix.iter()
        .filter(|&&(_, j)| {
            let sat = (j - NR) % MAXSAT + 1;
            rtk.ssat[sat - 1].sys == sys
        })
        .count()
}

#[test]
fn golden_glo_ar_utest() {
    // 4 GPS + 3 GLONASS: one reference per constellation
    let mut rtk = make_rtk(0, true);
    let ix = ddidx_entry(&mut rtk, 1, 1, 0);
    assert_eq!(pairs_of(&rtk, &ix, 1), 3, "glonass_ar off GPS pairs");
    assert_eq!(pairs_of(&rtk, &ix, 4), 0, "glonass_ar off GLONASS pairs");

    let mut rtk = make_rtk(1, true);
    let ix = ddidx_entry(&mut rtk, 1, 1, 0);
    assert_eq!(pairs_of(&rtk, &ix, 1), 3, "glonass_ar on GPS pairs");
    assert_eq!(pairs_of(&rtk, &ix, 4), 2, "glonass_ar on GLONASS pairs");

    // GLONASS only, AR off: no pairs, search aborts before lambda()
    let mut rtk = make_rtk(0, false);
    assert_eq!(resamb_lambda_entry(&mut rtk, 1, 1, 0), -1);
    assert_eq!(rtk.nb_ar, 0);
}
