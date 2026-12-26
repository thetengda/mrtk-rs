//! fidelity: src/pos/mrtk_ppp.c ppp_gfslip (#802) — fixed-threshold
//! geometry-free jump detection with previous-long-interval rate removal.

use mrtk_core::time::epoch2time;
use mrtk_ppp::ppp::{ppp_gfslip, PppSsat};

const THRES: f64 = 0.05;

struct Seq {
    ssat: PppSsat,
    t0: f64,
    g: f64,
}

impl Seq {
    fn new() -> Self {
        let mut seq = Self {
            ssat: PppSsat::default(),
            t0: 0.0,
            g: 1.0,
        };
        assert!(!seq.step(0.0, 0.0));
        seq
    }

    fn step(&mut self, dt: f64, dg: f64) -> bool {
        self.t0 += dt;
        self.g += dg;
        let time = epoch2time(&[2026.0, 5.0, 5.0, 0.0, 0.0, 0.0]).timeadd(self.t0);
        ppp_gfslip(&mut self.ssat, 1, time, self.g, THRES)
    }
}

#[test]
fn upstream_thirty_second_interval_has_no_rate_removal() {
    let mut s = Seq::new();
    assert!(!s.step(30.0, 0.04));
    assert!(s.step(30.0, 0.06));
    assert!(!s.step(30.0, 0.04));
    assert!(s.step(30.0, 0.06));
}

#[test]
fn upstream_long_interval_removes_previous_steady_rate() {
    let mut s = Seq::new();
    assert!(s.step(120.0, 0.10));
    assert!(!s.step(120.0, 0.10));
    assert!(!s.step(120.0, 0.12));
    assert!(s.step(120.0, 0.29));
    assert!(s.step(120.0, 0.10));
    assert!(!s.step(120.0, 0.10));
}

#[test]
fn upstream_rate_applies_only_between_long_intervals() {
    let mut s = Seq::new();
    assert!(s.step(120.0, 0.10));
    assert!(!s.step(120.0, 0.10));
    assert!(s.step(30.0, 0.06));

    let mut s = Seq::new();
    assert!(!s.step(30.0, 0.04));
    assert!(s.step(120.0, 0.10));
    assert!(!s.step(120.0, 0.10));
}

#[test]
fn upstream_fractional_backward_and_subthreshold_cases() {
    let mut s = Seq::new();
    assert!(!s.step(30.043, 0.04));
    assert!(s.step(30.043, 0.06));

    let mut s = Seq::new();
    assert!(s.step(-120.0, 0.10));
    assert!(!s.step(-120.0, 0.10));
    assert!(s.step(-120.0, 0.29));

    let mut s = Seq::new();
    assert!(s.step(120.0, 0.30));
    assert!(!s.step(120.0, 0.04));
}
