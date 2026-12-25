//! fidelity: tests/utest/t_freqidx.c — code2freq_idx slot mapping + getcodepri orders.
use mrtk_io::sigplan::*;
use mrtk_nav::has::CODE_L8I;

fn idx(sys: u32, obs: &str) -> i32 {
    code2freq_idx(sys, obs2code(obs), None)
}
fn pri(sys: u32, obs: &str, opt: &str, plan: Option<&SigPlan>) -> i32 {
    getcodepri(sys, obs2code(obs), opt, plan)
}

#[test]
fn freqidx_vectors() {
    assert!(
        idx(SYS_GPS, "1C") == 0 && idx(SYS_GPS, "2W") == 1 && idx(SYS_GPS, "5Q") == 2,
        "GPS L1/L2/L5"
    );
    assert_eq!(idx(SYS_GAL, "1C"), 0);
    assert_eq!(idx(SYS_GAL, "5Q"), 1, "GAL E5a -> 1");
    assert_eq!(idx(SYS_GAL, "7Q"), 2, "GAL E5b -> 2");
    assert_eq!(idx(SYS_GAL, "6C"), 3, "GAL E6 -> 3");
    assert_eq!(idx(SYS_GAL, "8I"), 4, "GAL E5a+b -> 4");
    assert_eq!(idx(SYS_QZS, "1C"), 0);
    assert_eq!(idx(SYS_QZS, "5Q"), 1, "QZS L5 -> 1");
    assert_eq!(idx(SYS_QZS, "2L"), 2, "QZS L2 -> 2");
    assert_eq!(idx(SYS_QZS, "6L"), 3, "QZS L6 -> 3");
    // QZS L1 default priority MRTK order L>X>S>C
    assert!(
        pri(SYS_QZS, "1L", "", None) > pri(SYS_QZS, "1X", "", None)
            && pri(SYS_QZS, "1X", "", None) > pri(SYS_QZS, "1S", "", None)
            && pri(SYS_QZS, "1S", "", None) > pri(SYS_QZS, "1C", "", None),
        "QZS L1 default L>X>S>C"
    );
    // claslib plan override C>S>L>X>Z
    let mut clas = SigPlan::default_layout();
    apply_claslib_ppprtk_obsdef(&mut clas);
    assert!(
        pri(SYS_QZS, "1C", "", Some(&clas)) > pri(SYS_QZS, "1S", "", Some(&clas))
            && pri(SYS_QZS, "1S", "", Some(&clas)) > pri(SYS_QZS, "1L", "", Some(&clas))
            && pri(SYS_QZS, "1L", "", Some(&clas)) > pri(SYS_QZS, "1X", "", Some(&clas))
            && pri(SYS_QZS, "1X", "", Some(&clas)) > pri(SYS_QZS, "1Z", "", Some(&clas)),
        "claslib C>S>L>X>Z"
    );
    // explicit option -JL1X overrides everything: exact match 15, others 0
    assert_eq!(pri(SYS_QZS, "1X", "-JL1X", Some(&clas)), 15);
    assert_eq!(pri(SYS_QZS, "1C", "-JL1X", Some(&clas)), 0);
    // default plan keeps MRTK order
    assert!(pri(SYS_QZS, "1L", "", None) > pri(SYS_QZS, "1C", "", None));
    // BDS slots
    assert_eq!(idx(SYS_CMP, "2I"), 0, "BDS B1I -> 0");
    assert_eq!(idx(SYS_CMP, "6I"), 1, "BDS B3 -> 1");
    assert_eq!(idx(SYS_CMP, "7I"), 2, "BDS B2b -> 2");
    assert_eq!(idx(SYS_CMP, "1P"), 3, "BDS B1C -> 3");
    assert_eq!(idx(SYS_CMP, "5P"), 4, "BDS B2a -> 4");
    // Galileo E5a+b obs-code roundtrip and GLONASS slots/no-G3 contract
    assert_eq!(obs2code("8I"), CODE_L8I);
    assert_eq!(code2obs(CODE_L8I), "8I");
    assert_eq!(idx(SYS_GLO, "1C"), 0, "GLO G1 -> 0");
    assert_eq!(idx(SYS_GLO, "2C"), 1, "GLO G2 -> 1");
    assert_eq!(idx(SYS_GLO, "3Q"), -1, "GLO G3 has no obsdef slot");
}
