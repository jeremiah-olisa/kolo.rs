//! Literal configuration shared across the PostgreSQL adapter.
//!
//! Pool sizing, identifier limits, the sequence retry budget and the few
//! sentinel values the adapter compares against live here so they are defined
//! once instead of drifting between modules.

/// Conservative pool size for the scaffold. Tune per deployment.
pub(crate) const DEFAULT_MAX_CONNECTIONS: u32 = 5;

/// PostgreSQL truncates identifiers at 63 bytes; reject longer ones early.
pub(crate) const MAX_IDENTIFIER_LEN: usize = 63;

/// Attempts allowed before `record_entry` gives up on sequence allocation.
pub(crate) const MAX_SEQUENCE_ATTEMPTS: usize = 20;

/// Base delay in milliseconds, multiplied by the attempt number between retries.
pub(crate) const RETRY_BASE_DELAY_MILLIS: u64 = 5;

/// Journal source that bypasses the accounting-period lock.
pub(crate) const SOURCE_CLOSING: &str = "closing";

/// Genesis link for the `FinanceAuditEntries` access chain.
pub(crate) const AUDIT_GENESIS_HASH: &str = "GENESIS";

/// Preimage version prefix for the `FinanceAuditEntries` access chain.
pub(crate) const AUDIT_CHAIN_VERSION: &str = "audit-v2";
