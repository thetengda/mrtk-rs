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

/// fidelity: upstream gzip lane — literal .gz/.GZ inputs inflate in-process
/// through zlib. There is no gzip-magic fallback: plain bytes named .gz are
/// rejected, gzip bytes without the extension stay compressed, and corrupt
/// archives fail in place without touching the working directory.
pub fn read_file_maybe_gz(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let bytes = std::fs::read(path)?;
    let gz = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext == "gz" || ext == "GZ");
    if gz {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..]).read_to_end(&mut out)?;
        return Ok(out);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::read_file_maybe_gz;
    use std::io::Write;

    fn gz_bytes(payload: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(payload).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn gz_extension_controls_decompression_like_upstream() {
        /* fidelity: upstream rtk_uncompress dispatches on a literal .gz/.GZ
        extension, not gzip magic; gzread/gzdirect rejects a plain file named
        .gz even though zlib's transparent read would copy it unchanged. */
        let dir = std::env::temp_dir().join(format!("mrtk-io-gz-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let compressed = gz_bytes(b"RINEX\n");
        let plain = b"not gzip\n";

        let valid_upper = dir.join("VALID.GZ");
        std::fs::write(&valid_upper, &compressed).unwrap();
        assert_eq!(read_file_maybe_gz(&valid_upper).unwrap(), b"RINEX\n");

        let plain_gz = dir.join("plain.gz");
        std::fs::write(&plain_gz, plain).unwrap();
        assert!(
            read_file_maybe_gz(&plain_gz).is_err(),
            "upstream gzip -d/gzdirect semantics reject a plain file named .gz"
        );

        let corrupt = dir.join("corrupt.gz");
        std::fs::write(
            &corrupt,
            [0x1f, 0x8b, 0x08, 0, 0, 0, 0, 0, 0, 0xff, b'b', b'a', b'd'],
        )
        .unwrap();
        assert!(read_file_maybe_gz(&corrupt).is_err());

        let magic_without_extension = dir.join("compressed-rinex");
        std::fs::write(&magic_without_extension, &compressed).unwrap();
        assert_eq!(
            read_file_maybe_gz(&magic_without_extension).unwrap(),
            compressed,
            "upstream does not uncompress a gzip member without a .gz extension"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
