//! time helpers shared by the L6 lanes — fidelity: time2gpst/gpst2time

use mrtk_core::time::Gtime;

/// fidelity: time2gpst — (sow, week)
pub fn time2gpst(t: Gtime) -> (f64, i32) {
    let t0 = Gtime::gpst(0, 0.0);
    let sec = t.timediff(&t0);
    let week = (sec / 604800.0).floor() as i32;
    (sec - week as f64 * 604800.0, week)
}
