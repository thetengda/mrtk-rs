//! Precise ephemeris/clock data types. fidelity: mrtklib peph_t/pclk_t semantics.

use mrtk_core::time::Gtime;

/// Precise satellite position+clock at one epoch.
/// Positions in metres (SP3 files carry km; converted at parse time).
#[derive(Debug, Clone, Copy)]
pub struct Peph {
    pub time: Gtime,
    pub sat: i32,
    pub pos: [f64; 3],
    /// clock offset (s); None when the file carries the 999999.999999 sentinel
    pub clock: Option<f64>,
    pub std: [f32; 4],
}
