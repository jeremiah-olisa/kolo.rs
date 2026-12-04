//! Environment variable loader for `kolo-store-postgres`.

use kolo_core::KoloError;

use crate::constants::{
    KOLO_DB_ACQUIRE_TIMEOUT_MS, KOLO_DB_IDLE_IN_TRANSACTION_TIMEOUT_MS, KOLO_DB_IDLE_TIMEOUT_MS,
    KOLO_DB_LOCK_TIMEOUT_MS, KOLO_DB_MAX_CONNECTIONS, KOLO_DB_MAX_LIFETIME_MS,
    KOLO_DB_MIN_CONNECTIONS, KOLO_DB_PGBOUNCER, KOLO_DB_STATEMENT_CACHE_CAPACITY,
    KOLO_DB_STATEMENT_TIMEOUT_MS, KOLO_RLS_ENABLED,
};
use crate::postgres_config::PostgresConfig;

/// Load [`PostgresConfig`] from process environment variables, falling back to safe defaults.
pub(crate) fn load_postgres_config() -> Result<PostgresConfig, KoloError> {
    let mut cfg = PostgresConfig::default();
    if let Some(val) = parse_u32_env(KOLO_DB_MAX_CONNECTIONS)? {
        if val == 0 {
            return Err(KoloError::Config(format!(
                "{KOLO_DB_MAX_CONNECTIONS} must be > 0"
            )));
        }
        cfg.max_connections = val;
    }
    if let Some(val) = parse_u32_env(KOLO_DB_MIN_CONNECTIONS)? {
        cfg.min_connections = val;
    }
    if let Some(val) = parse_u64_env(KOLO_DB_IDLE_TIMEOUT_MS)? {
        if val == 0 {
            return Err(KoloError::Config(format!(
                "{KOLO_DB_IDLE_TIMEOUT_MS} must be > 0"
            )));
        }
        cfg.idle_timeout_ms = val;
    }
    if let Some(val) = parse_u64_env(KOLO_DB_MAX_LIFETIME_MS)? {
        if val == 0 {
            return Err(KoloError::Config(format!(
                "{KOLO_DB_MAX_LIFETIME_MS} must be > 0"
            )));
        }
        cfg.max_lifetime_ms = val;
    }
    if let Some(val) = parse_usize_env(KOLO_DB_STATEMENT_CACHE_CAPACITY)? {
        cfg.statement_cache_capacity = val;
    }
    if let Some(val) = parse_bool_env(KOLO_DB_PGBOUNCER)? {
        cfg.pgbouncer = val;
    }
    if let Some(val) = parse_u64_env(KOLO_DB_STATEMENT_TIMEOUT_MS)? {
        cfg.statement_timeout_ms = val;
    }
    if let Some(val) = parse_u64_env(KOLO_DB_LOCK_TIMEOUT_MS)? {
        cfg.lock_timeout_ms = val;
    }
    if let Some(val) = parse_u64_env(KOLO_DB_IDLE_IN_TRANSACTION_TIMEOUT_MS)? {
        cfg.idle_in_transaction_timeout_ms = val;
    }
    if let Some(val) = parse_u64_env(KOLO_DB_ACQUIRE_TIMEOUT_MS)? {
        if val == 0 {
            return Err(KoloError::Config(format!(
                "{KOLO_DB_ACQUIRE_TIMEOUT_MS} must be > 0"
            )));
        }
        cfg.acquire_timeout_ms = val;
    }
    if let Some(val) = parse_bool_env(KOLO_RLS_ENABLED)? {
        cfg.rls_enabled = val;
    }
    Ok(cfg)
}

fn parse_u32_env(name: &str) -> Result<Option<u32>, KoloError> {
    match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => raw
            .trim()
            .parse::<u32>()
            .map(Some)
            .map_err(|e| KoloError::Config(format!("{name} must be an integer: {e}"))),
        _ => Ok(None),
    }
}

fn parse_u64_env(name: &str) -> Result<Option<u64>, KoloError> {
    match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => raw
            .trim()
            .parse::<u64>()
            .map(Some)
            .map_err(|e| KoloError::Config(format!("{name} must be an integer: {e}"))),
        _ => Ok(None),
    }
}

fn parse_usize_env(name: &str) -> Result<Option<usize>, KoloError> {
    match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => raw
            .trim()
            .parse::<usize>()
            .map(Some)
            .map_err(|e| KoloError::Config(format!("{name} must be an integer: {e}"))),
        _ => Ok(None),
    }
}

fn parse_bool_env(name: &str) -> Result<Option<bool>, KoloError> {
    match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => match raw.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(Some(true)),
            "0" | "false" | "no" | "off" => Ok(Some(false)),
            _ => Err(KoloError::Config(format!(
                "{name} must be true/false, got {raw:?}"
            ))),
        },
        _ => Ok(None),
    }
}
