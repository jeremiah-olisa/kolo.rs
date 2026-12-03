use std::ffi::{c_char, CStr, CString};

use kolo_core::KoloError;

/// Borrow a caller-owned NUL-terminated UTF-8 string.
///
/// # Safety
/// `value` must be null or a valid NUL-terminated string.
pub(crate) unsafe fn read_string(value: *const c_char) -> Result<String, KoloError> {
    if value.is_null() {
        return Err(KoloError::Validation("null C string".to_owned()));
    }
    CStr::from_ptr(value)
        .to_str()
        .map(str::to_owned)
        .map_err(|_| KoloError::Validation("C string is not UTF-8".to_owned()))
}

/// Copy a Rust string into a C-owned allocation for the caller to free.
pub(crate) fn leak(value: &str) -> *mut c_char {
    match CString::new(value) {
        Ok(value) => value.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Release a string previously produced by [`leak`].
///
/// # Safety
/// `value` must be a pointer returned by [`leak`] and not freed twice.
pub(crate) unsafe fn free(value: *mut c_char) {
    if !value.is_null() {
        drop(CString::from_raw(value));
    }
}
