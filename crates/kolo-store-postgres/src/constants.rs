//! Literal configuration shared across the PostgreSQL adapter.
//!
//! Pool sizing, identifier limits, the sequence retry budget and the few
//! sentinel values the adapter compares against live here so they are defined
//! once instead of drifting between modules.

/// Default pool size, large enough for concurrent write suites without
/// starving callers while still bounded.
pub(crate) const DEFAULT_MAX_CONNECTIONS: u32 = 20;

/// Default per-statement timeout in milliseconds (`57014`).
pub(crate) const DEFAULT_STATEMENT_TIMEOUT_MS: u64 = 5_000;

/// Default lock-wait timeout in milliseconds (`55P03`).
pub(crate) const DEFAULT_LOCK_TIMEOUT_MS: u64 = 2_000;

/// Default idle-in-transaction session timeout in milliseconds.
pub(crate) const DEFAULT_IDLE_IN_TRANSACTION_TIMEOUT_MS: u64 = 10_000;

/// Default pool connection acquire timeout in milliseconds.
pub(crate) const DEFAULT_ACQUIRE_TIMEOUT_MS: u64 = 5_000;

/// PostgreSQL truncates identifiers at 63 bytes; reject longer ones early.
pub(crate) const MAX_IDENTIFIER_LEN: usize = 63;

/// Attempts allowed before `record_entry` gives up on sequence allocation.
pub(crate) const MAX_SEQUENCE_ATTEMPTS: usize = 100;

/// Base delay in milliseconds for exponential jittered backoff.
pub(crate) const DEFAULT_RETRY_BASE_DELAY_MILLIS: u64 = 5;

/// Maximum backoff delay in milliseconds between retries.
pub(crate) const DEFAULT_RETRY_CAP_DELAY_MILLIS: u64 = 250;

/// Total wall-clock retry deadline in milliseconds per write.
pub(crate) const DEFAULT_RETRY_DEADLINE_MILLIS: u64 = 15_000;

/// Environment variable overriding [`DEFAULT_MAX_CONNECTIONS`].
pub(crate) const KOLO_DB_MAX_CONNECTIONS: &str = "KOLO_DB_MAX_CONNECTIONS";

/// Environment variable overriding [`DEFAULT_STATEMENT_TIMEOUT_MS`].
pub(crate) const KOLO_DB_STATEMENT_TIMEOUT_MS: &str = "KOLO_DB_STATEMENT_TIMEOUT_MS";

/// Environment variable overriding [`DEFAULT_LOCK_TIMEOUT_MS`].
pub(crate) const KOLO_DB_LOCK_TIMEOUT_MS: &str = "KOLO_DB_LOCK_TIMEOUT_MS";

/// Environment variable overriding [`DEFAULT_IDLE_IN_TRANSACTION_TIMEOUT_MS`].
pub(crate) const KOLO_DB_IDLE_IN_TRANSACTION_TIMEOUT_MS: &str =
    "KOLO_DB_IDLE_IN_TRANSACTION_TIMEOUT_MS";

/// Environment variable overriding [`DEFAULT_ACQUIRE_TIMEOUT_MS`].
pub(crate) const KOLO_DB_ACQUIRE_TIMEOUT_MS: &str = "KOLO_DB_ACQUIRE_TIMEOUT_MS";

/// Environment variable enabling deploy-time Row-Level Security mode.
pub(crate) const KOLO_RLS_ENABLED: &str = "KOLO_RLS_ENABLED";

/// Finance tables that participate in optional RLS mode.
pub(crate) const RLS_FINANCE_TABLES: [&str; 7] = [
    "Accounts",
    "Books",
    "JournalEntries",
    "JournalLines",
    "AccountingPeriods",
    "FinanceAuditEntries",
    "BalanceSnapshots",
];

/// Journal source that bypasses the accounting-period lock.
pub(crate) const SOURCE_CLOSING: &str = "closing";

/// Genesis link for the `FinanceAuditEntries` access chain.
pub(crate) const AUDIT_GENESIS_HASH: &str = "GENESIS";

/// Preimage version prefix for the `FinanceAuditEntries` access chain.
pub(crate) const AUDIT_CHAIN_VERSION: &str = "audit-v2";
