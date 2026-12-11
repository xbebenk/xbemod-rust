//! Error types for xbeMod.

use thiserror::Error;

/// Top-level error type used across all crates.
#[derive(Debug, Error)]
pub enum XbeModError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("TOML parse error: {0}")]
    Toml(#[from] toml::de::Error),

    #[error("anyhow error: {0}")]
    Anyhow(#[from] anyhow::Error),

    #[error("image processing error: {0}")]
    Image(String),

    #[error("screen capture error: {0}")]
    Capture(String),

    #[error("emulator error: {0}")]
    Emulator(String),

    #[error("vision error: {0}")]
    Vision(String),

    #[error("config validation error: {0}")]
    Config(String),

    #[error("OCR error: {0}")]
    Ocr(String),

    #[error("CSV parse error: {0}")]
    Csv(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("bot stopped")]
    Stopped,

    #[error("game update required; bot halted")]
    UpdateRequired,

    #[error("unknown error: {0}")]
    Unknown(String),
}

pub type Result<T> = std::result::Result<T, XbeModError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_error_conversion() {
        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "missing");
        let e: XbeModError = io_err.into();
        assert!(matches!(e, XbeModError::Io(_)));
    }

    #[test]
    fn anyhow_error_conversion() {
        let ah_err = anyhow::anyhow!("something failed");
        let e: XbeModError = ah_err.into();
        assert!(matches!(e, XbeModError::Anyhow(_)));
    }
}
