//! Key material compiled into the crate.
//!
//! Production keys are supplied at runtime by the composition root. Only the
//! development key lives here, and it must never sign real ledger history.

/// Key id reported by `StaticHashKeyProvider::dev()`.
pub const DEV_KEY_ID: &str = "dev-key";

/// Deterministic key for tests and single-process embedding.
pub const DEV_HASH_KEY: &[u8] = b"kolo-dev-key-32-bytes-long-000000";
