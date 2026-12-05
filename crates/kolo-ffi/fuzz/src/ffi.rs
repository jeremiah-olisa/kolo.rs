//! Thin wrappers around the four `extern "C"` symbols.
//!
//! Calls go through the real exported functions (`kolo_ffi::kolo_call` is the
//! same `#[no_mangle] extern "C"` item the cdylib exports). Every non-NULL
//! result is released with `kolo_free`, so the 10,000+ case loop checks the
//! ownership contract as it goes.

use std::ffi::c_char;

fn c_string(bytes: &[u8]) -> Vec<u8> {
    let mut buffer = Vec::with_capacity(bytes.len() + 1);
    buffer.extend_from_slice(bytes);
    buffer.push(0);
    buffer
}

fn pointer(buffer: &Option<Vec<u8>>) -> *const c_char {
    buffer
        .as_ref()
        .map_or(std::ptr::null(), |value| value.as_ptr() as *const c_char)
}

/// Returns true when the ABI returned a non-NULL string.
pub fn call(operation: Option<&[u8]>, request: Option<&[u8]>) -> bool {
    let operation = operation.map(c_string);
    let request = request.map(c_string);
    let result = unsafe { kolo_ffi::kolo_call(pointer(&operation), pointer(&request)) };
    let non_null = !result.is_null();
    if non_null {
        unsafe { kolo_ffi::kolo_free(result) };
    }
    non_null
}

/// Returns true when the ABI returned a non-NULL string.
pub fn call_as(
    token: Option<&[u8]>,
    secret: Option<&[u8]>,
    operation: Option<&[u8]>,
    request: Option<&[u8]>,
) -> bool {
    let token = token.map(c_string);
    let secret = secret.map(c_string);
    let operation = operation.map(c_string);
    let request = request.map(c_string);
    let result = unsafe {
        kolo_ffi::kolo_call_as(
            pointer(&token),
            pointer(&secret),
            pointer(&operation),
            pointer(&request),
        )
    };
    let non_null = !result.is_null();
    if non_null {
        unsafe { kolo_ffi::kolo_free(result) };
    }
    non_null
}

pub fn init(
    database_url: Option<&[u8]>,
    schema: Option<&[u8]>,
    organisation: Option<&[u8]>,
    hmac_key_base64: Option<&[u8]>,
    key_id: Option<&[u8]>,
) -> i32 {
    let database_url = database_url.map(c_string);
    let schema = schema.map(c_string);
    let organisation = organisation.map(c_string);
    let hmac_key_base64 = hmac_key_base64.map(c_string);
    let key_id = key_id.map(c_string);
    unsafe {
        kolo_ffi::kolo_init(
            pointer(&database_url),
            pointer(&schema),
            pointer(&organisation),
            pointer(&hmac_key_base64),
            pointer(&key_id),
        )
    }
}

pub fn free_null() {
    unsafe { kolo_ffi::kolo_free(std::ptr::null_mut()) };
}
