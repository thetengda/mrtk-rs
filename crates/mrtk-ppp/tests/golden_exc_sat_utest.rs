//! golden reproduction of upstream utest_ppp_ar_exc_sat.c — partial-AR
//! exclusion semantics against the crate implementation.

use mrtk_ppp::ar::{exc_sat_par, search_amb_lambda_entry};
use mrtk_ppp::ppp::{Ppp, PppOptions};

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

fn upstream_run(amb: f64, var: f64) -> isize {
    const NA: usize = NS - 1;
    let mut ppp = Ppp::new(PppOptions::default());
    let sat1s: Vec<i32> = (2..=5).collect(); // searched subset excludes the lowest sat6
    let sat2s: Vec<i32> = vec![1; NA];
    let mut q = vec![0.0f64; NA * NA];
    for i in 0..NA {
        q[i + i * NA] = var;
    }
    let a = vec![amb; NA];
    let mut nn = vec![0.0f64; NA * 2];
    let mut flag = vec![false; 300];
    flag[6 - 1] = true; // stale flag outside the searched subset; upstream clears it
    let nfix = search_amb_lambda_entry(&mut ppp, &sat1s, &sat2s, &q, &a, &mut nn, NA, &mut flag);
    assert_eq!(nfix, 0, "failed search fixes nothing");

    let mut sat1: Vec<i32> = (2..=6).collect();
    let mut sat2: Vec<i32> = vec![1; NS];
    let el1: Vec<f64> = (0..NS)
        .map(|i| (70.0 - 10.0 * i as f64).to_radians())
        .collect();
    exc_sat_par(&mut sat1, &mut sat2, &el1, NS, &flag);
    let mut idx = -1isize;
    for (i, &s) in sat1.iter().enumerate() {
        if s == 0 {
            idx = if idx == -1 { i as isize } else { -2 };
        }
    }
    idx
}

#[test]
fn exc_sat_lambda_failure_upstream_vectors() {
    assert_eq!(
        upstream_run(0.1, 0.0),
        (NS - 2) as isize,
        "LD factorisation error: lowest pair of the subset excluded"
    );
    assert_eq!(
        upstream_run(3.0, 1e-4),
        (NS - 2) as isize,
        "zero residual: lowest pair of the subset excluded"
    );
    assert_eq!(
        upstream_run(f64::NAN, 1e-4),
        (NS - 2) as isize,
        "NaN ambiguity: lowest pair of the subset excluded"
    );
}
