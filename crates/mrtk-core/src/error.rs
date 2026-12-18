use thiserror::Error;

#[derive(Debug, Error)]
pub enum MrtkError {
    #[error("invalid time: {0}")]
    InvalidTime(String),
    #[error("singular matrix")]
    SingularMatrix,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(String),
}
