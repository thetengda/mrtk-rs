#![allow(
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::question_mark
)]
//! SPP engine. fidelity: src/pos/mrtk_spp.c pntpos/rescode/estpos (MRTKLIB develop @ b9bf8206)
//! v1 scope: broadcast ephemeris (+ precise injection via pntpos_ext), single frequency per system, GPS+GLO+GAL+CMP+QZS,
//! Klobuchar iono + Saastamoinen trop, elevation-weighted LSQ. No RAIM/velocity yet.

pub mod spp;
pub use spp::{pntpos, pntpos_ext, pntpos_with_init, SatData, SppObs, SppOptions, SppSolution};

pub mod prange;
