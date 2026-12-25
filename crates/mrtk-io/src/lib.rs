//! File format readers. fidelity ports of MRTKLIB parsing semantics.

pub mod bias_sinex;
pub mod clk;
pub mod dcb;
pub mod erp;
pub mod fcb;
pub mod ionex;
pub mod rinex2_nav;
pub mod rinex2_obs;
pub mod rinex_nav;
pub mod rinex_obs;
pub mod sig;
pub mod sigplan;
pub mod sp3;
pub use mrtk_nav::satpos::NavSys;
pub use rinex_nav::{parse_nav_record, read_rinex_nav};

/// fidelity: upstream gzip lane — compressed RINEX (.gz, magic 1f 8b) inflates
/// in-process through zlib, so no external gzip command is ever needed and a
/// corrupt archive fails in place without touching the working directory
pub fn read_file_maybe_gz(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let bytes = std::fs::read(path)?;
    if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..]).read_to_end(&mut out)?;
        return Ok(out);
    }
    Ok(bytes)
}
