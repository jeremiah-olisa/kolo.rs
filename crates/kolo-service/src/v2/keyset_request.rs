//! Reject offset pagination and attach a keyset cursor.

use kolo_core::KoloError;
use serde_json::Value;

use crate::constants::OFFSET_PAGINATION_KEYS;

/// Attach a keyset cursor and reject offset pagination. The cursor value is
/// passed through verbatim; v2 does not reinterpret the v1 cursor encoding.
pub fn keyset_request(mut request: Value, cursor: Option<Value>) -> Result<Value, KoloError> {
    let object = request
        .as_object_mut()
        .ok_or_else(|| KoloError::Validation("read request must be a JSON object".into()))?;
    reject_offset_keys(object)?;

    if let Some(cursor) = cursor {
        object.insert("cursor".to_owned(), cursor);
    }

    Ok(request)
}

/// Refuse any offset-style pagination key before a request is dispatched.
fn reject_offset_keys(object: &serde_json::Map<String, Value>) -> Result<(), KoloError> {
    for forbidden in OFFSET_PAGINATION_KEYS {
        if object.contains_key(forbidden) {
            return Err(KoloError::Validation(format!(
                "offset pagination key {forbidden:?} is not supported; pass a keyset cursor"
            )));
        }
    }
    Ok(())
}
