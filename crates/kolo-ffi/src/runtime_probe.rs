//! Detect whether the calling thread already owns a Tokio runtime.

/// True when `block_on` on this thread would panic with a runtime conflict.
///
/// `Handle::try_current` looks at the thread-local runtime context, so a call
/// from inside `#[tokio::main]` or `Runtime::block_on` is detected before the
/// library touches its own runtime.
pub(crate) fn has_current_runtime() -> bool {
    tokio::runtime::Handle::try_current().is_ok()
}
