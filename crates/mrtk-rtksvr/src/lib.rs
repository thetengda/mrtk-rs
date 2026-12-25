//! fidelity: mrtk_rtksvr.c — RTK server control struct lifecycle.
//! rtksvrinit semantics: a struct of ANY content becomes the canonical initial
//! state (Rust reproduction is semantic — upstream's byte-exact memcmp lanes
//! are a C-layout property, documented exception; every value-level assertion
//! of utest_rtksvr_init is reproduced)

pub mod config;
pub mod decode;
pub mod lifecycle;
pub mod position;
pub mod ppp_realtime;
pub mod rcvcmd;
pub mod rcvevent;
pub mod stat;
pub mod svr;
