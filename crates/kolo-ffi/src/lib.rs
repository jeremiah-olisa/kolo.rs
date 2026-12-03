//! Minimal C ABI over the dispatcher.
//!
//! `kolo_init` builds the same ledger the HTTP door uses, and `kolo_call`
//! forwards one `call(op, json)` request. This is the shim a C# P/Invoke
//! adapter can sit on; it deliberately exposes no store or SQL handles.

use std::ffi::c_char;

mod call;
mod constants;
mod init;
mod state;
mod strings;

/// Initialise the global ledger. Returns 0 on success, 1 on failure.
///
/// # Safety
/// All pointers must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn kolo_init(
    database_url: *const c_char,
    schema: *const c_char,
    organisation_id: *const c_char,
    hmac_key_base64: *const c_char,
    key_id: *const c_char,
) -> i32 {
    unsafe {
        init::initialise(
            database_url,
            schema,
            organisation_id,
            hmac_key_base64,
            key_id,
        )
    }
}

/// Run one operation. The caller owns the returned string and must release it
/// with `kolo_free`.
///
/// # Safety
/// `operation` and `request_json` must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn kolo_call(
    operation: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    unsafe { call::call(operation, request_json) }
}

/// Run one operation as the principal in a verified HS256 bearer token.
/// The tenant is taken only from the signed claims.
///
/// # Safety
/// All pointers must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn kolo_call_as(
    token: *const c_char,
    auth_secret: *const c_char,
    operation: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    unsafe { call::call_as(token, auth_secret, operation, request_json) }
}

/// Free a string returned by [`kolo_call`].
///
/// # Safety
/// `value` must be a pointer returned by `kolo_call` and not freed twice.
#[no_mangle]
pub unsafe extern "C" fn kolo_free(value: *mut c_char) {
    unsafe { strings::free(value) };
}
