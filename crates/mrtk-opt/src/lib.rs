//! mrtk-opt: faithful port of the MRTKLIB options system — sysopts table,
//! str2opt/opt2str machinery, TOML + legacy .conf loaders with deprecation
//! aliases and diagnostics. fidelity: src/pos/mrtk_options.c + src/core/mrtk_toml.c

pub mod types;
pub mod enums;
pub mod legacy;
pub mod toml;
pub mod conf;
pub mod toml_tables;

pub use types::{FilOpt, OptAux, PrcOpt, SnrMaskOpt, SolOpt};
