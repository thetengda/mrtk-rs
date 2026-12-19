//! engine state + per-epoch orchestration.
//!
//! fidelity: mrtk_ppp_rtk.c ppp_rtk_pos — the per-epoch filter cycle:
//! time update → correction retrieval → satellite positions → measurement
//! update (niter × MAXREF nested refinement with two-stage filtering) →
//! ambiguity resolution → solution write. CLAS-facing integration points
//! (bank retrieval, grid selection, zdres correction) are wired through the
//! mrtk-clas crate.

use crate::state::StateLayout;

pub const SOLQ_NONE: i32 = 0;
pub const SOLQ_FIX: i32 = 1;
pub const SOLQ_FLOAT: i32 = 2;
pub const SOLQ_SINGLE: i32 = 5;
/// reference-satellite refinement depth (fidelity: MAXREF)
pub const MAXREF: usize = 3;
/// correction gap bridging window (s)
pub const CLAS_GAP_BRIDGE: f64 = 30.0;

/// solution outcome of one epoch
pub struct Solution {
    pub stat: i32,
    pub rr: [f64; 6],
    pub ratio: f64,
    pub ns: usize,
    pub age: f64,
    pub refid: i32,
}

/// engine persistent state — the rtk_t equivalent for the PPP-RTK lane
pub struct PppRtkEngine {
    pub layout: StateLayout,
    pub x: Vec<f64>,
    pub p: Vec<f64>,
    pub q: Vec<f64>,
    pub xa: Vec<f64>,
    pub pa: Vec<f64>,
    /// time since last update
    pub tt: f64,
    /// per-satellite tracking state
    pub ssat: Vec<crate::resamb::SsatAr>,
    pub sol: Solution,
    /// float-persistence counter (fidelity: prtk_ctx.float_count)
    pub float_count: usize,
    pub prev_time: f64,
}

impl PppRtkEngine {
    pub fn new(nf: usize, iono_est: bool, trop_est: i32) -> Self {
        let layout = StateLayout::new(nf, false, iono_est, trop_est);
        let nx = layout.nx();
        Self {
            layout,
            x: vec![0.0; nx],
            p: vec![0.0; nx * nx],
            q: vec![0.0; nx * nx],
            xa: vec![0.0; nx],
            pa: vec![0.0; nx * nx],
            tt: 0.0,
            ssat: (0..300)
                .map(|_| crate::resamb::SsatAr {
                    sys: 0,
                    lock: vec![0; nf.max(2)],
                    slip: vec![0; nf.max(2)],
                    vsat: vec![false; nf.max(2)],
                    el: 0.0,
                    fix: vec![0; nf.max(2)],
                })
                .collect(),
            sol: Solution {
                stat: SOLQ_NONE,
                rr: [0.0; 6],
                ratio: 0.0,
                ns: 0,
                age: 0.0,
                refid: 0,
            },
            float_count: 0,
            prev_time: 0.0,
        }
    }
}
