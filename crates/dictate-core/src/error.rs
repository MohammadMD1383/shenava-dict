use thiserror::Error;

pub type Result<T> = std::result::Result<T, DictateError>;

#[derive(Debug, Error)]
pub enum DictateError {
    #[error("configuration error: {0}")]
    Config(String),

    #[error("model error: {0}")]
    Model(String),

    #[error("audio error: {0}")]
    Audio(String),

    #[error("hotkey error: {0}")]
    Hotkey(String),

    #[error("text injection error: {0}")]
    Injector(String),

    #[error("unsupported on this platform: {0}")]
    Unsupported(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("HTTP error: {0}")]
    Http(String),

    #[error("checksum mismatch for {file}: expected {expected}, got {actual}")]
    Checksum {
        file: String,
        expected: String,
        actual: String,
    },
}
