//! fidelity: tests/utest/t_obsdef.c — default layout, apply_pppsig trimming and
//! non-stacking restore semantics, never-built plan = default layout.
use mrtk_io::sigplan::*;

fn gal(p: Option<&SigPlan>, idx: usize) -> i32 {
    freq_idx2freq_num(SYS_GAL, idx, p)
}
fn gps(p: Option<&SigPlan>, idx: usize) -> i32 {
    freq_idx2freq_num(SYS_GPS, idx, p)
}

#[test]
fn obsdef_vectors() {
    let mut plan = SigPlan::default_layout();
    // default: GAL E1,E5a,E5b,E6,E5ab = 1,5,7,6,8
    assert!(
        gal(Some(&plan), 0) == 1
            && gal(Some(&plan), 1) == 5
            && gal(Some(&plan), 2) == 7
            && gal(Some(&plan), 3) == 6
            && gal(Some(&plan), 4) == 8,
        "GAL default"
    );
    assert!(
        gps(Some(&plan), 0) == 1 && gps(Some(&plan), 1) == 2 && gps(Some(&plan), 2) == 5,
        "GPS default"
    );
    let other = plan;
    apply_pppsig(&mut plan, &[1, 0, 1, 0, 0]);
    assert!(
        gal(Some(&plan), 0) == 1 && gal(Some(&plan), 1) == 7 && gal(Some(&plan), 2) == 0,
        "GAL E1-E5b trimmed"
    );
    assert!(
        gps(Some(&plan), 0) == 1 && gps(Some(&plan), 1) == 5 && gps(Some(&plan), 2) == 0,
        "GPS L1-L5 trimmed"
    );
    // selections do not stack: re-applying restores the default-table bands
    apply_pppsig(&mut plan, &[0, 0, 0, 0, 0]);
    assert_eq!(gal(Some(&plan), 1), 5, "GAL idx1 restored to E5a");
    assert_eq!(gps(Some(&plan), 1), 2, "GPS idx1 restored to L2");
    // a second independent plan keeps the default layout
    assert!(gal(Some(&other), 1) == 5 && gal(Some(&other), 2) == 7 && gps(Some(&other), 2) == 5);
    // a never-built plan (set=false) resolves as the default layout
    let zero = SigPlan::default();
    assert!(
        gal(Some(&zero), 1) == 5 && gal(Some(&zero), 4) == 8 && gps(Some(&zero), 2) == 5,
        "never-built = default"
    );
    // and so does a NULL plan
    assert!(
        gal(None, 1) == 5 && gal(None, 4) == 8 && gps(None, 2) == 5,
        "null plan = default"
    );
    // upstream #600 independence/frequency lookup assertions
    apply_pppsig(&mut plan, &[1, 0, 1, 0, 0]);
    assert!(
        freq_num2freq_idx(SYS_GPS, 5, Some(&plan)) == 1
            && freq_num2freq_idx(SYS_GPS, 5, Some(&other)) == 2
            && freq_num2freq_idx(SYS_GPS, 2, Some(&plan)) == -1,
        "freq_num2freq_idx follows its own plan"
    );
    assert!(
        freq_num2freq(SYS_GPS, 2, 0, Some(&plan)) == 0.0
            && freq_num2freq(SYS_GPS, 2, 0, Some(&other)) == FREQ2
            && freq_num2freq(SYS_GPS, 2, 0, None) == FREQ2,
        "freq_num2freq follows its own plan"
    );
    // mrtk_sigplan_default restores the full multi-band layout from any state
    let plan = SigPlan::default_layout();
    assert!(
        gal(Some(&plan), 1) == 5
            && gal(Some(&plan), 2) == 7
            && gal(Some(&plan), 3) == 6
            && gal(Some(&plan), 4) == 8,
        "default restores GAL multi-band layout"
    );
    assert_eq!(gps(Some(&plan), 2), 5, "default restores GPS L5");
}
