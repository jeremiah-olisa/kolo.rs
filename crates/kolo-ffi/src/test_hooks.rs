//! Test-only operation hooks, compiled only under the `panic-test` feature.
//!
//! The feature exists so integration tests can prove panic containment and
//! error rendering through the real C boundary. It is not part of the default
//! build and must never be enabled for a shipped library.

#[cfg(feature = "panic-test")]
use kolo_core::KoloError;
#[cfg(feature = "panic-test")]
use serde_json::Value;

/// Intercept a reserved test operation. Returns `None` for real operations.
#[cfg(feature = "panic-test")]
pub(crate) fn dispatch(operation: &str, request_json: &str) -> Option<*mut std::ffi::c_char> {
    match operation {
        "ffi.__test_panic" => panic!("panic-test operation invoked"),
        "ffi.__test_error" => Some(crate::errors::kolo(&test_error(request_json))),
        _ => None,
    }
}

/// Production build: no test operations exist.
#[cfg(not(feature = "panic-test"))]
pub(crate) fn dispatch(_operation: &str, _request_json: &str) -> Option<*mut std::ffi::c_char> {
    None
}

#[cfg(feature = "panic-test")]
fn test_error(request_json: &str) -> KoloError {
    let request: Value = serde_json::from_str(request_json).unwrap_or(Value::Null);
    let variant = request["variant"].as_str().unwrap_or_default();
    let message = request["message"]
        .as_str()
        .unwrap_or("test message")
        .to_owned();
    match variant {
        "validation" => KoloError::Validation(message),
        "permission_denied" => KoloError::PermissionDenied(message),
        "config" => KoloError::Config(message),
        "not_found" => KoloError::NotFound(message),
        "conflict" => KoloError::Conflict(message),
        "period_locked" => KoloError::PeriodLocked(message),
        "integrity" => KoloError::Integrity(message),
        "store" => KoloError::Store(message),
        "timeout" => KoloError::Timeout(message),
        "serialization" => KoloError::Serialization(invalid_json()),
        _ => KoloError::Validation(format!("unknown test variant: {variant}")),
    }
}

#[cfg(feature = "panic-test")]
fn invalid_json() -> serde_json::Error {
    serde_json::from_str::<Value>("{").expect_err("invalid test JSON")
}
