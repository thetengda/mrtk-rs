//! fidelity: tests/utest/t_ppp_gfslip.c — exact upstream step sequence for the
//! rate-learning geometry-free slip detector.
use mrtk_core::time::{epoch2time, Gtime};
use mrtk_ppp::ppp::{ppp_gfslip, PppSsat};

struct Seq {
    ssat: PppSsat,
    t0: f64,
    g: f64,
}

impl Seq {
    fn new() -> Self {
        let mut s = Seq {
            ssat: PppSsat::default(),
            t0: 0.0,
            g: 1.0,
        };
        assert!(!s.step(0.0, 0.0), "first value: nothing to compare");
        s
    }
    fn step(&mut self, dt: f64, dg: f64) -> bool {
        self.t0 += dt;
        self.g += dg;
        let time = epoch2time(&[2026.0, 5.0, 5.0, 0.0, 0.0, 0.0]).timeadd(self.t0);
        let _ = Gtime::default();
        ppp_gfslip(&mut self.ssat, time, self.g, 0.05)
    }
}

#[test]
fn upstream_step_sequence() {
    let mut s = Seq::new();
    assert!(!s.step(30.0, 0.04));
    assert!(s.step(30.0, 0.06));
    assert!(!s.step(30.0, 0.04));
    assert!(s.step(30.0, 0.06), "a steady rate is not removed at 30 s");

    let mut s = Seq::new();
    assert!(s.step(120.0, 0.10), "no rate yet: fixed threshold");
    assert!(!s.step(120.0, 0.10));
    assert!(!s.step(120.0, 0.12));
    assert!(s.step(120.0, 0.10 + 0.19), "one L1 cycle on top");
    assert!(
        s.step(120.0, 0.10),
        "rate learned over the slip: flagged again"
    );
    assert!(!s.step(120.0, 0.10));

    let mut s = Seq::new();
    assert!(s.step(120.0, 0.10));
    assert!(!s.step(120.0, 0.10));
    assert!(
        s.step(30.0, 0.06),
        "0.06-0.10/120*30=0.035 but the interval is 30 s"
    );

    let mut s = Seq::new();
    assert!(!s.step(30.0, 0.04));
    assert!(s.step(120.0, 0.10), "the 30 s rate is not extrapolated");
    assert!(!s.step(120.0, 0.10));

    let mut s = Seq::new();
    assert!(!s.step(30.043, 0.04));
    assert!(s.step(30.043, 0.06));

    let mut s = Seq::new();
    assert!(s.step(-120.0, 0.10));
    assert!(!s.step(-120.0, 0.10));
    assert!(s.step(-120.0, 0.10 + 0.19));

    let mut s = Seq::new();
    assert!(s.step(120.0, 0.30));
    assert!(!s.step(120.0, 0.04));
}
