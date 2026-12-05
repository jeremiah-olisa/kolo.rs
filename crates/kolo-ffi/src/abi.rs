//! ABI version reporting and the typed major-version check.

use std::ffi::c_char;

use serde_json::json;

use crate::constants::{ABI_MAJOR_MASK, KOLO_ABI_VERSION};
use crate::strings::leak;

/// Return the encoded ABI version of the loaded library.
pub(crate) fn version() -> u32 {
    KOLO_ABI_VERSION
}

/// Compare the host's compiled-in version with the loaded library.
///
/// Returns `{"ok":true}` when the major halves agree, or
/// `{"code":"abi_mismatch","message":...}` when they do not.
pub(crate) fn check(host_version: u32) -> *mut c_char {
    if majors_match(host_version, KOLO_ABI_VERSION) {
        return leak(&json!({ "ok": true }).to_string());
    }
    let message = format!(
        "host ABI version {host_version} is incompatible with library ABI version {}",
        KOLO_ABI_VERSION
    );
    let body = json!({ "code": "abi_mismatch", "message": message });
    leak(&body.to_string())
}

/// True when the major halves of two encoded versions agree.
pub(crate) fn majors_match(left: u32, right: u32) -> bool {
    (left & ABI_MAJOR_MASK) == (right & ABI_MAJOR_MASK)
}
