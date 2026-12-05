use thiserror::Error;

mod body;

pub use body::public_body;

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

    #[error("timeout: {0}")]
    Timeout(String),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl KoloError {
    /// Replace a message that may embed internal identifiers with a caller-safe
    /// one. The variant is preserved, so the transport status and the stable
    /// code do not change between detailed and redacted modes.
    pub fn redact(self, generic: &str) -> Self {
        match self {
            Self::Validation(_) => Self::Validation(generic.to_owned()),
            Self::PermissionDenied(_) => Self::PermissionDenied(generic.to_owned()),
            Self::NotFound(_) => Self::NotFound(generic.to_owned()),
            Self::Conflict(_) => Self::Conflict(generic.to_owned()),
            Self::PeriodLocked(_) => Self::PeriodLocked(generic.to_owned()),
            // Config, Integrity, Store and Serialization already hide their
            // inner text from callers at the transport boundary.
            other => other,
        }
    }

    /// Caller-facing message used by every transport.
    ///
    /// Client-facing variants echo their detail. Internal variants
    /// (`Config`, `Integrity`, `Store`, `Timeout`, `Serialization`) keep their
    /// stable code but return a redacted message, so database text,
    /// configuration details and hash material never reach a caller.
    pub fn public_message(&self) -> String {
        match self {
            Self::Validation(message)
            | Self::PermissionDenied(message)
            | Self::NotFound(message)
            | Self::Conflict(message)
            | Self::PeriodLocked(message) => message.clone(),
            Self::Config(_) => "configuration invalid".to_owned(),
            Self::Integrity(_) => "ledger integrity check failed".to_owned(),
            Self::Store(_) => "storage operation failed".to_owned(),
            Self::Timeout(_) => "storage operation timed out".to_owned(),
            Self::Serialization(_) => "request or response serialization failed".to_owned(),
        }
    }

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
            Self::Timeout(_) => "timeout",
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

#[cfg(test)]
mod tests;
