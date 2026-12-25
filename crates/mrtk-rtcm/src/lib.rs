// bit-layout protocol port: index arithmetic (bit positions, slot masks,
// per-satellite strides) is clearer as explicit indexing than iterator chains
#![allow(clippy::needless_range_loop)]

//! mrtk-rtcm: RTCM 2/3 wire protocol — fidelity: src/rtcm/mrtk_rtcm*.c.
//!
//! Current scope: frame handling, MSM encode/decode subsets, navigation
//! ephemeris decode, legacy 1004/1012 lanes, RTCM2 fragments, local correction
//! grid messages, and cssr2rtcm3 scheduling helpers. The upstream message-type
//! matrix, SSR message families, generic file-input wrappers, and full encoder
//! surface are not complete.

pub mod frame;
pub mod lclcorr;
pub mod legacy;
pub mod msm;
pub mod rtcm;

pub mod c2r;
pub mod ephdec;
pub mod rtcm2;
