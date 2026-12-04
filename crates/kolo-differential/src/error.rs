//! One error type for every subcommand.

use kolo_core::KoloError;

#[derive(Debug, thiserror::Error)]
pub enum DiffError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("ledger: {0}")]
    Ledger(#[from] KoloError),
    #[error("database: {0}")]
    Database(String),
    #[error("{0}")]
    Message(String),
}

impl DiffError {
    pub fn message(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }
}
