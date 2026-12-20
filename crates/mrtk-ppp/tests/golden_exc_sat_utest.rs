//! golden reproduction of upstream utest_ppp_ar_exc_sat.c — partial-AR
//! exclusion semantics against the crate implementation.

use mrtk_ppp::ar::exc_sat_par;

const NS: usize = 5;

#[test]
fn exc_sat_upstream_vectors() {
    // descending elevation; flag the lowest satellite — it must be excluded
    let mut sat1: Vec<i32> = (2..=6).collect();
    let mut sat2: Vec<i32> = vec![1; NS];
    let el1: Vec<f64> = (0..NS)
        .map(|i| (70.0 - 10.0 * i as f64).to_radians())
        .collect();
    let mut flag = vec![false; 300];
    flag[6 - 1] = true; // sat 6 (the lowest) stale
    exc_sat_par(&mut sat1, &mut sat2, &el1, NS, &flag);
    assert_eq!(sat1[NS - 1], 0, "flagged lowest pair excluded");
    assert_eq!(sat2[NS - 1], 0);
    assert!(sat1[..NS - 1].iter().all(|&s| s != 0), "others intact");

    // nothing flagged: nothing excluded
    let mut sat1 = vec![2i32];
    let mut sat2 = vec![1i32];
    let el1 = vec![0.5f64];
    let flag = vec![false; 300];
    exc_sat_par(&mut sat1, &mut sat2, &el1, 1, &flag);
    assert_ne!(sat1[0], 0, "nothing flagged: nothing excluded");

    // multiple flagged: the LOWEST elevation one goes first
    let mut sat1: Vec<i32> = (2..=6).collect();
    let mut sat2: Vec<i32> = vec![1; NS];
    let el1: Vec<f64> = (0..NS)
        .map(|i| (70.0 - 10.0 * i as f64).to_radians())
        .collect();
    let mut flag2 = vec![false; 300];
    flag2[2 - 1] = true; // highest elevation flagged
    flag2[4 - 1] = true; // mid flagged
    exc_sat_par(&mut sat1, &mut sat2, &el1, NS, &flag2);
    assert_eq!(sat1[2], 0, "the lower-elevation flagged sat excluded first");
    assert_ne!(sat1[0], 0, "higher flagged survives the first round");
}
