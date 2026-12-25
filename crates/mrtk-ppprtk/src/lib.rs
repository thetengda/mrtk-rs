//! PPP-RTK engine (VRS/double-difference) — fidelity port of
//! mrtklib src/pos/mrtk_ppp_rtk.c.
//!
//! status: skeleton + verified utility layer. the filter chain
//! (udpos/ddres/filter2/resamb) lands incrementally against the upstream
//! benchmark vectors.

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
