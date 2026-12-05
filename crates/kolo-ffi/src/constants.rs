//! Literal C-ABI configuration.

/// Encoded ABI version: major in the high 16 bits, minor in the low 16 bits.
///
/// A host must compare the major half against `ABI_MAJOR_MASK`; the C header
/// exposes the same value as `KOLO_ABI_VERSION`.
pub const KOLO_ABI_VERSION: u32 = 0x0001_0000;

/// Mask that isolates the major version.
pub const ABI_MAJOR_MASK: u32 = 0xFFFF_0000;

/// `kolo_init` return code when the ledger was built and installed.
pub const INIT_SUCCESS: i32 = 0;

/// `kolo_init` return code for invalid arguments or configuration.
pub const INIT_CONFIG: i32 = 1;

/// `kolo_init` return code for unusable HMAC key material.
pub const INIT_KEY: i32 = 2;

/// `kolo_init` return code when the store could not be reached.
pub const INIT_STORE: i32 = 3;

/// `kolo_init` return code when initialization panicked.
pub const INIT_PANIC: i32 = 4;

/// `kolo_init` return code when a ledger is already installed.
pub const INIT_ALREADY_INITIALISED: i32 = 5;

/// Smallest decoded HMAC key the ledger accepts.
pub(crate) const MIN_HMAC_KEY_LEN: usize = 16;
