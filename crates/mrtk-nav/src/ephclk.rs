//! Broadcast ephemeris clock at transmission time. fidelity: ephclk (mrtk_eph.c)

use crate::Nav;
use mrtk_core::time::Gtime;

/// satellite clock bias (s) at time t for sat, iterating the clock equation.
/// fidelity: ephclk — returns None if no ephemeris within tolerance.
pub fn ephclk(time: Gtime, sat: i32, nav: &Nav) -> Option<f64> {
    let eph = nav.eph_for(sat, time)?;
    // broadcast clock model with relativistic correction applied in eph2clk upstream;
    // here use the simple polynomial as ephclk does (it delegates to eph2clk).
    let mut t = time.timediff(&eph.toc);
    for _ in 0..2 {
        t = time.timediff(&eph.toc) - (eph.f0 + eph.f1 * t + eph.f2 * t * t);
    }
    Some(eph.f0 + eph.f1 * t + eph.f2 * t * t)
}
