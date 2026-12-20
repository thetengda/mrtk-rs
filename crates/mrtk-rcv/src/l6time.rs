//! time helpers shared by the L6 lanes — fidelity: time2gpst/gpst2time

use mrtk_core::time::Gtime;

/// fidelity: time2gpst — (sow, week)
pub fn time2gpst(t: Gtime) -> (f64, i32) {
    /* fidelity: integer-second arithmetic before the fractional part — the
    f64 subtraction of large epochs would lose sub-µs precision otherwise */
    let (week, tow) = t.time2gpst();
    (tow, week)
}
