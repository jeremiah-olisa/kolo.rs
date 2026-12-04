//! Runtime configuration for [`crate::PostgresStore`].

use crate::constants::{
    DEFAULT_ACQUIRE_TIMEOUT_MS, DEFAULT_IDLE_IN_TRANSACTION_TIMEOUT_MS, DEFAULT_LOCK_TIMEOUT_MS,
    DEFAULT_MAX_CONNECTIONS, DEFAULT_RETRY_BASE_DELAY_MILLIS, DEFAULT_RETRY_CAP_DELAY_MILLIS,
    DEFAULT_RETRY_DEADLINE_MILLIS, DEFAULT_STATEMENT_TIMEOUT_MS, MAX_SEQUENCE_ATTEMPTS,
};

/// Connection pool, timeout, retry, and RLS settings for [`crate::PostgresStore`].
#[derive(Clone, Debug)]
pub struct PostgresConfig {
    pub max_connections: u32,
    pub statement_timeout_ms: u64,
    pub lock_timeout_ms: u64,
    pub idle_in_transaction_timeout_ms: u64,
    pub acquire_timeout_ms: u64,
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
            statement_timeout_ms: DEFAULT_STATEMENT_TIMEOUT_MS,
            lock_timeout_ms: DEFAULT_LOCK_TIMEOUT_MS,
            idle_in_transaction_timeout_ms: DEFAULT_IDLE_IN_TRANSACTION_TIMEOUT_MS,
            acquire_timeout_ms: DEFAULT_ACQUIRE_TIMEOUT_MS,
            rls_enabled: false,
            max_sequence_attempts: MAX_SEQUENCE_ATTEMPTS,
            retry_base_ms: DEFAULT_RETRY_BASE_DELAY_MILLIS,
            retry_cap_ms: DEFAULT_RETRY_CAP_DELAY_MILLIS,
            retry_deadline_ms: DEFAULT_RETRY_DEADLINE_MILLIS,
        }
    }
}
