//! fidelity: cssr2rtcm3_sched.h — output epoch quantization for the cssr2rtcm3
//! converter: floor to the interval grid (epsilon pulls a tow rounded just
//! below a boundary onto it), no catch-up after gaps, duplicates/backward
//! times yield no epoch.

use mrtk_core::time::Gtime;

/// fidelity: c2r_next_epoch — returns true and writes the epoch when the PVT
/// time falls into a new interval
pub fn c2r_next_epoch(pvt: Gtime, iv: f64, last: Gtime, t: &mut Gtime) -> bool {
    let (tow, week) = time2gpst_pub(pvt);
    let e = Gtime::gpst(week, (tow / iv + 1e-6).floor() * iv);
    if last.sec != 0 && e.timediff(&last) < 1e-3 {
        return false;
    }
    *t = e;
    true
}

/// fidelity: time2gpst — (sow, week)
pub fn time2gpst_pub(t: Gtime) -> (f64, i32) {
    let t0 = Gtime::gpst(0, 0.0);
    let sec = t.timediff(&t0);
    let week = (sec / 604800.0).floor() as i32;
    (sec - week as f64 * 604800.0, week)
}
