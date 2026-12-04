//! Runtime configuration for [`crate::PostgresStore`].

use crate::constants::{
    DEFAULT_ACQUIRE_TIMEOUT_MS, DEFAULT_IDLE_IN_TRANSACTION_TIMEOUT_MS, DEFAULT_IDLE_TIMEOUT_MS,
    DEFAULT_LOCK_TIMEOUT_MS, DEFAULT_MAX_CONNECTIONS, DEFAULT_MAX_LIFETIME_MS,
    DEFAULT_MIN_CONNECTIONS, DEFAULT_RETRY_BASE_DELAY_MILLIS, DEFAULT_RETRY_CAP_DELAY_MILLIS,
    DEFAULT_RETRY_DEADLINE_MILLIS, DEFAULT_STATEMENT_CACHE_CAPACITY, DEFAULT_STATEMENT_TIMEOUT_MS,
    MAX_SEQUENCE_ATTEMPTS,
};

/// Connection pool, timeout, retry, and RLS settings for [`crate::PostgresStore`].
#[derive(Clone, Debug)]
pub struct PostgresConfig {
    pub max_connections: u32,
    pub min_connections: u32,
    pub idle_timeout_ms: u64,
    pub max_lifetime_ms: u64,
    pub statement_timeout_ms: u64,
    pub lock_timeout_ms: u64,
    pub idle_in_transaction_timeout_ms: u64,
    pub acquire_timeout_ms: u64,
    /// Zero disables the sqlx prepared-statement cache. Forced to zero when
    /// [`Self::pgbouncer`] is set, because transaction pooling cannot route a
    /// named statement to the same server connection.
    pub statement_cache_capacity: usize,
    /// Deploy behind PgBouncer's transaction pooling: disables the statement
    /// cache and skips session-level `SET`, which would leak between clients.
    pub pgbouncer: bool,
    pub rls_enabled: bool,
    pub max_sequence_attempts: usize,
    pub retry_base_ms: u64,
    pub retry_cap_ms: u64,
    pub retry_deadline_ms: u64,
}

impl Default for PostgresConfig {
    fn default() -> Self {
        Self {
            max_connections: DEFAULT_MAX_CONNECTIONS,
            min_connections: DEFAULT_MIN_CONNECTIONS,
            idle_timeout_ms: DEFAULT_IDLE_TIMEOUT_MS,
            max_lifetime_ms: DEFAULT_MAX_LIFETIME_MS,
            statement_timeout_ms: DEFAULT_STATEMENT_TIMEOUT_MS,
            lock_timeout_ms: DEFAULT_LOCK_TIMEOUT_MS,
            idle_in_transaction_timeout_ms: DEFAULT_IDLE_IN_TRANSACTION_TIMEOUT_MS,
            acquire_timeout_ms: DEFAULT_ACQUIRE_TIMEOUT_MS,
            statement_cache_capacity: DEFAULT_STATEMENT_CACHE_CAPACITY,
            pgbouncer: false,
            rls_enabled: false,
            max_sequence_attempts: MAX_SEQUENCE_ATTEMPTS,
            retry_base_ms: DEFAULT_RETRY_BASE_DELAY_MILLIS,
            retry_cap_ms: DEFAULT_RETRY_CAP_DELAY_MILLIS,
            retry_deadline_ms: DEFAULT_RETRY_DEADLINE_MILLIS,
        }
    }
}

impl PostgresConfig {
    /// Effective cache size: PgBouncer transaction pooling always forces zero.
    pub fn effective_statement_cache_capacity(&self) -> usize {
        if self.pgbouncer {
            0
        } else {
            self.statement_cache_capacity
        }
    }
}
