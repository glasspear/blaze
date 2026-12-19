use thiserror::Error;

#[derive(Debug, Error)]
pub enum BlazeError {
    #[error("Watch not connected: {0}")]
    WatchNotConnected(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Invalid path: {0}")]
    InvalidPath(String),

    #[error("CRC mismatch for {path}: expected {expected:#010x}, got {actual:#010x}")]
    CrcMismatch {
        path: String,
        expected: u32,
        actual: u32,
    },

    #[error("FIT error: {0}")]
    Fit(String),

    #[error("XML error: {0}")]
    Xml(String),

    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Provider error ({provider}): {message}")]
    Provider { provider: String, message: String },

    #[error("Serial error: {0}")]
    Serial(String),

    #[error("Command error: {0}")]
    Command(String),

    #[error("Not implemented: {0}")]
    NotImplemented(String),

    #[error("Not found: {0}")]
    NotFound(String),
}

pub type Result<T> = std::result::Result<T, BlazeError>;
