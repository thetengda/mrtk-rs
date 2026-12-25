#![allow(
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::question_mark,
    clippy::len_zero,
    clippy::manual_memcpy
)]
// index-loop style is deliberate: 1:1 line correspondence with the C source for audit
//! PPP (precise point positioning) engine.
//! fidelity: src/pos/mrtk_ppp.c — multi-system dual-frequency, ztd-est,
//! no-dynamics realtime/postprocessing lane.
//! Column-major covariance. Current fixed no-dynamics state layout:
//!   x[0..3]                   receiver position ECEF (m)
//!   x[3..10]                  per-system receiver clocks (m) — IC(k)=NP+k
//!   x[10]                     ztd (m) — IT=NP+NC
//!   x[11..11+MAXSAT]          slant iono per sat — II(s)=NP+NC+NT+(s)-1
//!   x[NR+MAXSAT*f+(s-1)]      phase bias per sat per freq (m) — IB
pub mod ar;
pub mod iono_corr;
pub mod outstat;
pub mod ppp;
pub mod ssr_meas;
