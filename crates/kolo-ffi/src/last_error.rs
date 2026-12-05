//! The most recent `kolo_init` failure, readable through `kolo_last_error`.

use std::ffi::c_char;
use std::sync::{Mutex, MutexGuard};

use crate::strings::leak;

/// Last init failure. `None` means no failure has been recorded.
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Record why init failed. The message is diagnostic text for the host.
pub(crate) fn set(message: impl Into<String>) {
    *lock() = Some(message.into());
}

/// Clear the channel after a successful init.
pub(crate) fn clear() {
    *lock() = None;
}

/// Return a fresh copy of the last failure, or `NULL` when none was recorded.
///
/// Each call allocates a new string so the caller can free it exactly once
/// with `kolo_free`; the stored value is never handed out directly.
pub(crate) fn current() -> *mut c_char {
    match lock().as_deref() {
        Some(message) => leak(message),
        None => std::ptr::null_mut(),
    }
}

/// Lock the channel, recovering from a poisoned mutex instead of panicking.
fn lock() -> MutexGuard<'static, Option<String>> {
    LAST_ERROR
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
