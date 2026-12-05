//! ABI-only error bodies that are not `KoloError` variants.

use std::ffi::c_char;

use kolo_core::KoloError;
use serde_json::json;

use crate::strings::leak;

/// Exact body for a panic that crossed an FFI handler before containment.
const INTERNAL_PANIC: &str = r#"{"code":"internal_panic","message":"internal error"}"#;

/// Exact body for a call made from a thread that already owns a runtime.
const RUNTIME_CONFLICT: &str =
    r#"{"code":"runtime_conflict","message":"a Tokio runtime is already running on this thread"}"#;

/// Body for a call made before `kolo_init` succeeded.
const NOT_INITIALISED: &str =
    r#"{"code":"configuration_invalid","message":"the ledger is not initialised"}"#;

/// Return the fixed internal-panic body as an owned allocation.
pub(crate) fn internal_panic() -> *mut c_char {
    leak(INTERNAL_PANIC)
}

/// Return the fixed runtime-conflict body as an owned allocation.
pub(crate) fn runtime_conflict() -> *mut c_char {
    leak(RUNTIME_CONFLICT)
}

/// Return the fixed not-initialised body as an owned allocation.
pub(crate) fn not_initialised() -> *mut c_char {
    leak(NOT_INITIALISED)
}

/// Render a `KoloError` exactly as the axum door would.
pub(crate) fn kolo(error: &KoloError) -> *mut c_char {
    leak(&kolo_core::error::public_body(error).to_string())
}

/// Serialize a successful dispatch result exactly as the dispatcher produced it.
pub(crate) fn value(value: &serde_json::Value) -> *mut c_char {
    leak(&value.to_string())
}

/// Render the transport `unauthorized` body used by `kolo_call_as`.
pub(crate) fn unauthorized(message: &str) -> *mut c_char {
    let body = json!({ "code": "unauthorized", "message": message });
    leak(&body.to_string())
}
