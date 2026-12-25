#![allow(
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::question_mark
)]
//! SPP engine. fidelity: src/pos/mrtk_spp.c pntpos/rescode/estpos (MRTKLIB develop @ b9bf8206)
//! current scope: broadcast ephemeris (+ precise/SSR injection through the
//! caller-visible extension paths), multi-GNSS single- or dual-frequency
//! operation depending on the caller lane, Klobuchar ionosphere, Saastamoinen
//! troposphere, elevation-weighted LSQ, optional TDCP/Doppler handling, robust
//! reweighting, validation and RAIM/FDE controls. Full upstream parity is not
//! claimed; see COVERAGE.md for SBAS/DCB and validation-matrix gaps.

pub mod spp;
pub use spp::{pntpos, pntpos_ext, pntpos_with_init, SatData, SppObs, SppOptions, SppSolution};

pub mod prange;
