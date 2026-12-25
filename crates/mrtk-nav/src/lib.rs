// fixed-width binary/text protocol ports: explicit indexing is clearer
#![allow(clippy::needless_range_loop)]

//! Navigation data structures and ephemeris selection.
//! fidelity: include/mrtklib/mrtk_eph.h, src/data/mrtk_eph.c (MRTKLIB develop @ b9bf8206)

pub mod eph;
pub mod ephclk;
pub mod exclude;
pub mod galinav;
pub mod glostr;
pub mod peph;
pub mod pppiono;
pub mod satpos;
pub use eph::{Eph, Geph, Nav, MAXDTOE, MAXDTOE_CMP, MAXDTOE_GAL, MAXDTOE_GLO, MAXDTOE_QZS};

pub mod bias_sinex;

pub mod has;

pub mod has_rs;

pub mod bds;
pub mod bdsraw;
pub mod irnraw;

pub mod b2b;

pub mod sbas;

pub mod lnav;

pub mod mcssr;
