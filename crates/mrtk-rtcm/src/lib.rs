// bit-layout protocol port: index arithmetic (bit positions, slot masks,
// per-satellite strides) is clearer as explicit indexing than iterator chains
#![allow(clippy::needless_range_loop)]

//! mrtk-rtcm: RTCM 2/3 wire protocol — v1 scope: frame layer + local correction
//! grid messages (2001/2002 family). fidelity: src/rtcm/mrtk_rtcm*.c

pub mod frame;
pub mod lclcorr;
pub mod legacy;
pub mod msm;
pub mod rtcm;

pub mod c2r;
pub mod ephdec;
pub mod rtcm2;
