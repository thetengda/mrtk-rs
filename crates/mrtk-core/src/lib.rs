//! mrtk-core: time systems, coordinate transforms and small dense linear algebra.
//!
//! Numeric kernels are fidelity ports of MRTKLIB (develop @ b9bf8206), itself a
//! descendant of RTKLIB (T. Takasu), MALIB (JAXA), MADOCALIB and CLASLIB.
//! Upstream copyrights retained per BSD 2-Clause.

pub mod bits;
pub mod coord;
pub mod error;
#[cfg(feature = "lapack-ffi")]
pub mod lapack;
pub mod linalg;
pub mod misc;
pub mod time;
pub use error::MrtkError;

#[cfg(test)]
mod tests {
    use crate::MrtkError;

    #[test]
    fn workspace_builds_and_error_is_enum() {
        let e = MrtkError::InvalidTime("x".into());
        assert!(format!("{e}").contains("x"));
    }
}

pub mod trace;
