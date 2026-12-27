//! mrtk-post: post-processing pipeline — fidelity: src/pos/mrtk_postpos.c.
//! postpos orchestrates input reading (obs/nav auto-detect), epoch looping,
//! engine dispatch by mode, and solution-file writing.

pub mod claspost;
pub mod postpos;
pub mod ppprtkpost;
pub mod sol;
