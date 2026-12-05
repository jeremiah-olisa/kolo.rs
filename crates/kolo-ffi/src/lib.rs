//! C ABI over the dispatcher.
//!
//! `kolo_init` builds the same ledger the HTTP door uses, and `kolo_call` /
//! `kolo_call_as` forward one `call(op, json)` request each. Every exported
//! function is panic-contained: no Rust unwind may cross the C boundary.
//!
//! ## Ownership
//!
//! Every `char *` returned by this library is a freshly allocated NUL-
//! terminated UTF-8 JSON document owned by the caller. Release it exactly once
//! with kolo_free. `kolo_free(NULL)` is a no-op. Passing any other pointer
//! to `kolo_free`, or freeing the same pointer twice, is outside the contract.

use std::ffi::c_char;

mod abi;
mod call;
mod constants;
mod errors;
mod init;
mod last_error;
mod panic;
mod runtime_probe;
mod state;
mod strings;
mod test_hooks;

pub use constants::KOLO_ABI_VERSION;

/// Return the encoded ABI version of the loaded library.
///
/// The value is `major << 16 | minor`. A host compares the major half of the
/// header version it was compiled against with this value; a mismatch is
/// reported as the typed `abi_mismatch` error by kolo_abi_check.
#[no_mangle]
pub extern "C" fn kolo_abi_version() -> u32 {
    abi::version()
}

/// Check that a host compiled against `host_abi_version` may use this library.
///
/// Returns an owned JSON string: `{"ok":true}` when the major versions match,
/// or `{"code":"abi_mismatch","message":"..."}` when they do not. The caller
/// must free the result with kolo_free. A mismatch is a typed error, never
/// a crash: the host should refuse to call any other function.
#[no_mangle]
pub extern "C" fn kolo_abi_check(host_abi_version: u32) -> *mut c_char {
    panic::contain_ptr(|| abi::check(host_abi_version))
}

/// Initialise the process-wide ledger.
///
/// Returns a typed code:
///
/// - `0` success
/// - `1` invalid configuration or arguments
/// - `2` unusable HMAC key material
/// - `3` the store could not be reached
/// - `4` initialization panicked
/// - `5` a ledger is already installed in this process
///
/// On any non-zero result kolo_last_error explains the failure. Only the
/// first successful call installs a ledger; later calls with valid arguments return `5` and leave
/// the first ledger serving. Isolation between configurations requires a new
/// process.
///
/// # Safety
/// All pointers must be valid NUL-terminated UTF-8 strings. `key_id` may be an
/// empty string but must not be `NULL`.
#[no_mangle]
pub unsafe extern "C" fn kolo_init(
    database_url: *const c_char,
    schema: *const c_char,
    organisation_id: *const c_char,
    hmac_key_base64: *const c_char,
    key_id: *const c_char,
) -> i32 {
    panic::contain_code(|| unsafe {
        init::initialise(
            database_url,
            schema,
            organisation_id,
            hmac_key_base64,
            key_id,
        )
    })
}

/// Return the most recent `kolo_init` failure, or `NULL` when none is recorded.
///
/// The returned string is a fresh allocation owned by the caller and must be
/// freed with kolo_free. Every call returns a new allocation, so two calls
/// never alias and each may be freed exactly once.
#[no_mangle]
pub extern "C" fn kolo_last_error() -> *mut c_char {
    panic::contain_ptr(last_error::current)
}

/// Run one operation as the ledger's init principal.
///
/// The init principal carries the wildcard permission, so this call is
/// allow-all. The result is the operation's JSON on success, or
/// `{"code":...,"message":...}` on failure. The caller owns the returned string
/// and must release it with kolo_free.
///
/// # Safety
/// `operation` and `request_json` must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn kolo_call(
    operation: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    panic::contain_ptr(|| unsafe { call::call(operation, request_json) })
}

/// Run one operation as the principal in a verified HS256 bearer token.
///
/// The tenant and permissions come only from the signed claims. An action that
/// requires a permission the token does not carry returns
/// `{"code":"permission_denied","message":...}`. An invalid token returns
/// `{"code":"unauthorized","message":"invalid bearer token"}`. The caller owns
/// the returned string and must release it with kolo_free.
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
    panic::contain_ptr(|| unsafe { call::call_as(token, auth_secret, operation, request_json) })
}

/// Free a string returned by this library.
///
/// `kolo_free(NULL)` is a no-op. Freeing a pointer twice, or passing a pointer
/// the library did not return, is outside the contract.
///
/// # Safety
/// `value` must be `NULL` or a pointer returned by this library that has not
/// previously been freed.
#[no_mangle]
pub unsafe extern "C" fn kolo_free(value: *mut c_char) {
    panic::contain_unit(|| unsafe { strings::free(value) });
}
