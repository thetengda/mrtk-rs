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
//! fidelity: src/pos/mrtk_ppp.c — GPS L1+L2, iono-est + ztd-est, kinematic no-dynamics v1.
//! Column-major covariance. State layout (GPS-only v1):
//!   x[0..3]    receiver position ECEF (m)
//!   x[3]       receiver clock (m)  — IC(0)=NP
//!   x[4]       ztd (m)             — IT=NP+NC
//!   x[5+s-1]   slant iono per sat  — II(s)=NP+NC+NT+(s)-1
//!   x[NR+MAXSAT*f+(s-1)] phase bias per sat per freq (m) — IB
pub mod ar;
pub mod iono_corr;
pub mod ppp;
pub mod ssr_meas;
