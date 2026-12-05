//! Panic containment for every `extern "C"` boundary.

use std::ffi::c_char;
use std::panic::{catch_unwind, UnwindSafe};

use crate::constants::INIT_PANIC;
use crate::errors;
use crate::last_error;

/// Run a C-returning body, converting any panic into the typed internal error.
pub(crate) fn contain_ptr<F>(body: F) -> *mut c_char
where
    F: FnOnce() -> *mut c_char + UnwindSafe,
{
    match catch_unwind(body) {
        Ok(value) => value,
        Err(_) => errors::internal_panic(),
    }
}

/// Run an init body, converting any panic into code `4` plus a last-error note.
pub(crate) fn contain_code<F>(body: F) -> i32
where
    F: FnOnce() -> i32 + UnwindSafe,
{
    match catch_unwind(body) {
        Ok(code) => code,
        Err(_) => {
            last_error::set("internal panic during kolo_init");
            INIT_PANIC
        }
    }
}

/// Run a `void` body and swallow a panic: no unwind may cross the boundary.
pub(crate) fn contain_unit<F>(body: F)
where
    F: FnOnce() + UnwindSafe,
{
    let _ = catch_unwind(body);
}
