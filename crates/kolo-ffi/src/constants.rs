//! Literal C-ABI configuration.

/// Smallest decoded HMAC key the ledger accepts.
pub(crate) const MIN_HMAC_KEY_LEN: usize = 16;

/// `kolo_init` return code when the ledger was built.
pub(crate) const INIT_SUCCESS: i32 = 0;

/// `kolo_init` return code when anything failed.
pub(crate) const INIT_FAILURE: i32 = 1;
