//! File format readers. fidelity ports of MRTKLIB parsing semantics.

pub mod rinex_nav;
pub use mrtk_nav::satpos::NavSys;
pub use rinex_nav::{parse_nav_record, read_rinex_nav};
