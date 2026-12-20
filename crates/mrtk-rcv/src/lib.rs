// bit-layout protocol port: explicit indexing is clearer than iterator chains
#![allow(clippy::needless_range_loop)]

//! receiver raw protocol decoders — fidelity: src/data/rcv/*
pub mod sbf;

pub mod l6route;

pub mod dgs;

pub mod mcssr;

pub mod l6time;

pub mod miono;

pub mod ubx;

pub mod qgc;

pub mod binex;
pub mod cres;
pub mod javad;
pub mod novatel;
pub mod ss2;
