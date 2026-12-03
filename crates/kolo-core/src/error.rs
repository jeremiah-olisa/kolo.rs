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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_replaces_identifier_text_and_keeps_the_kind() {
        let cases = [
            KoloError::NotFound("Account 3f2a not found.".to_owned()),
            KoloError::Validation("Account '1010' has postings".to_owned()),
            KoloError::Conflict("duplicate".to_owned()),
            KoloError::PeriodLocked("period 2026-03".to_owned()),
        ];
        for error in cases {
            let code = error.code();
            let redacted = error.redact("Account not found.");
            assert_eq!(redacted.code(), code, "redaction must not change the code");
            assert!(redacted.to_string().contains("Account not found."));
        }
    }

    #[test]
    fn redact_leaves_transport_safe_variants_untouched() {
        let original = KoloError::Store("connection refused".to_owned()).to_string();
        let redacted =
            KoloError::Store("connection refused".to_owned()).redact("Account not found.");
        assert_eq!(redacted.to_string(), original);
    }
}
