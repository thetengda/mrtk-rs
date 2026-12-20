#![allow(
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::question_mark,
    clippy::manual_memcpy,
    clippy::needless_borrow
)]
// index-loop style is deliberate: 1:1 line correspondence with the C source for audit
//! RTK relative positioning engine — fidelity port of MRTKLIB rtkpos/lambda.

pub mod detslp_ll;
pub mod holdamb;
pub mod lambda;
pub mod rtk;
pub mod udpos_dyn;

pub mod rcvevent;
