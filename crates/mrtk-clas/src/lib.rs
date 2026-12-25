//! mrtk-clas: CLAS (centimeter-level augmentation service) subsystem.
//!
//! Current scope: L6 frame routing/demux plus message decode, correction banks,
//! grid definition/selection/interpolation, satellite and atmospheric correction
//! reconstruction, ISB handling, compensated measurements, and OSR utility
//! primitives used by the PPP-RTK/VRS lanes. The SSR-to-observation generation
//! side (`ssr2obs`/`ssr2osr`) is still incomplete; see COVERAGE.md.
pub mod atmos;
pub mod bank;
pub mod bytestream;
pub mod compdisp;
pub mod corr;
pub mod corrmeas;
pub mod decode;
pub mod dispatch;
pub mod griddef;
pub mod gridsel;
pub mod health;
pub mod interp;
pub mod isb;
pub mod l6;
pub mod l6seq;
pub mod oload;
pub mod osrutil;
pub mod route;
pub mod satcorr;
pub mod ssr;
pub mod zdres;
