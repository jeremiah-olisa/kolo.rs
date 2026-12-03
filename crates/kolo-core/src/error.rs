use thiserror::Error;

/// Errors surfaced across the Rust core, transports and bindings.
///
/// Transports must map these variants to stable codes. They must not leak
/// database text or hash material to callers.
#[derive(Debug, Error)]
pub enum KoloError {
    #[error("validation failed: {0}")]
    Validation(String),

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    #[error("configuration invalid: {0}")]
    Config(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("period locked: {0}")]
    PeriodLocked(String),

    #[error("integrity violation: {0}")]
    Integrity(String),

    #[error("store error: {0}")]
    Store(String),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl KoloError {
    /// Stable machine-readable code used by every transport.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "validation_failed",
            Self::PermissionDenied(_) => "permission_denied",
            Self::Config(_) => "configuration_invalid",
            Self::NotFound(_) => "not_found",
            Self::Conflict(_) => "conflict",
            Self::PeriodLocked(_) => "period_locked",
            Self::Integrity(_) => "integrity_violation",
            Self::Store(_) => "store_error",
            Self::Serialization(_) => "serialization_error",
        }
    }
}

impl From<String> for KoloError {
    fn from(value: String) -> Self {
        Self::Store(value)
    }
}

impl From<&str> for KoloError {
    fn from(value: &str) -> Self {
        Self::Store(value.to_owned())
    }
}
