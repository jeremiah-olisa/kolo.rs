//! The single `{code, message}` error body shared by every transport.

use serde_json::{json, Value};

use crate::KoloError;

/// Render the transport-neutral error body.
///
/// The axum door and the C ABI both call this function, so the same
/// [`KoloError`] produces byte-identical JSON at every boundary. The key order
/// is stable because `serde_json` keeps object keys sorted.
pub fn public_body(error: &KoloError) -> Value {
    json!({
        "code": error.code(),
        "message": error.public_message(),
    })
}
