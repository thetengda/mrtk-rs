//! File format readers. fidelity ports of MRTKLIB parsing semantics.

pub mod rinex_nav;
pub mod rinex_obs;
pub mod sig;
pub mod sp3;
pub mod clk;
pub mod bias_sinex;
pub use mrtk_nav::satpos::NavSys;
pub use rinex_nav::{parse_nav_record, read_rinex_nav};
