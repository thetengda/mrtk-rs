//! golden reproduction of upstream utest_pppiono_region.c — MADOCA-PPP L6D
//! regions allocated when decoded (#331): first decode allocates, re-decode
//! overwrites in place, out-of-range refused, invalid kept-but-unused, area
//! search picks the containing area with STEC delay fact*coef.
use mrtk_core::coord::pos2ecef;
use mrtk_nav::pppiono::{
    miono_get_corr, pppiono_set_region, MionoArea, MionoRegion, PppIono, MIONO_MAX_ANUM,
    MIONO_MAX_RID,
};

const FREQ1: f64 = 1.57542e9;

fn make_region(anum: usize, lat: f64, lon: f64, stec: f64) -> MionoRegion {
    let mut re = MionoRegion::default();
    re.rvalid = true;
    re.narea = 1;
    let a = &mut re.area[anum];
    a.avalid = true;
    a.sid = 0;
    a.type_ = 0;
    a.ref_ = [lat, lon];
    a.span = [5.0, 5.0];
    a.sat[0].t0_time = 1700000000;
    a.sat[0].sqi = 9;
    a.sat[0].coef[0] = stec;
    re
}

fn count_regions(p: &PppIono) -> usize {
    p.re.iter().filter(|r| r.is_some()).count()
}

#[test]
fn golden_pppiono_region_utest() {
    let fact = 40.31e16 / FREQ1 / FREQ1;
    let llh = [35.0f64.to_radians(), 139.0f64.to_radians(), 0.0];
    let rr = pos2ecef(&llh);
    let mut p = PppIono::default();

    // no region received: nothing to search, nothing allocated
    assert_eq!(
        miono_get_corr(&rr, &mut p),
        0,
        "no correction without a region"
    );
    assert_eq!(count_regions(&p), 0, "search allocates nothing");

    // region id out of range
    let re = make_region(0, 35.0, 139.0, 10.0);
    assert_eq!(pppiono_set_region(&mut p, -1, &re), 0, "rid -1 refused");
    assert_eq!(
        pppiono_set_region(&mut p, MIONO_MAX_RID as i32, &re),
        0,
        "rid 256 refused"
    );
    assert_eq!(count_regions(&p), 0, "refused rid allocates nothing");

    // first and last region id; rover inside the last one's area only
    let re = make_region(0, -30.0, 20.0, 99.0);
    assert_eq!(pppiono_set_region(&mut p, 0, &re), 1, "rid 0 stored");
    let re = make_region(MIONO_MAX_ANUM - 1, 35.0, 139.0, 10.0);
    assert_eq!(
        pppiono_set_region(&mut p, MIONO_MAX_RID as i32 - 1, &re),
        1,
        "rid 255 stored"
    );
    assert_eq!(count_regions(&p), 2, "two regions allocated");

    assert_eq!(miono_get_corr(&rr, &mut p), 1, "correction from rid 255");
    assert_eq!(p.rid, MIONO_MAX_RID as i32 - 1);
    assert_eq!(p.anum, MIONO_MAX_ANUM as i32 - 1);
    assert_eq!(p.corr.t0[0], 1700000000, "G01 correction time");
    assert!(
        (p.corr.dly[0] - fact * 10.0).abs() < 1e-12,
        "G01 delay of 10 TECU: {}",
        p.corr.dly[0]
    );
    assert_eq!(p.corr.t0[1], 0, "G02 has no correction");

    // same region id again: new content
    let re = make_region(3, 35.0, 139.0, 20.0);
    assert_eq!(
        pppiono_set_region(&mut p, MIONO_MAX_RID as i32 - 1, &re),
        1,
        "rid 255 stored again"
    );
    assert_eq!(count_regions(&p), 2, "still two regions");
    assert_eq!(miono_get_corr(&rr, &mut p), 1);
    assert_eq!(p.anum, 3, "new area selected");
    assert!(
        (p.corr.dly[0] - fact * 20.0).abs() < 1e-12,
        "G01 delay of 20 TECU"
    );

    // invalid region kept but not used
    let mut re = make_region(3, 35.0, 139.0, 30.0);
    re.rvalid = false;
    assert_eq!(
        pppiono_set_region(&mut p, MIONO_MAX_RID as i32 - 1, &re),
        1,
        "invalid region stored"
    );
    assert_eq!(miono_get_corr(&rr, &mut p), 0, "invalid region not used");
}
