//! PPP-RTK engine (VRS/double-difference) — fidelity port of
//! mrtklib src/pos/mrtk_ppp_rtk.c.
//!
//! status: the main filter chain (state propagation, DD residuals, filter
//! update, ambiguity resolution, output-status records) is implemented and
//! exercised by the benchmark/replay lanes. Remaining upstream gaps are
//! generation-side SSR-to-observation conversion, complete postprocessing
//! harness coverage, and the documented sf/f9p/l1cl5 deep-water residuals.

pub mod ddres;
pub mod detslp;
pub mod doputil;
pub mod engine;
pub mod filter;
pub mod meas;
pub mod outstat;
pub mod resamb;
pub mod state;
pub mod udstate;

pub use doputil::*;
pub use state::*;
