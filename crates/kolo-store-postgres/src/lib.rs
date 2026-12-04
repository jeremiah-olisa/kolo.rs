//! PostgreSQL adapter for [`kolo_core::ports::KoloStore`].
//!
//! This crate is the only workspace crate allowed to import `sqlx` or name
//! PostgreSQL types. The schema name is validated before it is interpolated
//! into SQL; every user value is bound as a query parameter.
//!
//! Migrations live at the workspace root in `migrations/postgres`. They are
//! applied separately (for example with
//! `sqlx migrate run --source migrations/postgres`); this adapter does not run
//! them implicitly.

#[macro_export]
#[doc(hidden)]
macro_rules! rls_exec {
    ($self:expr, $tx:expr, $q:expr, $op:ident) => {
        match $tx.as_mut() {
            Some(t) => $q.$op(&mut **t).await,
            None => $q.$op(&$self.pool).await,
        }
    };
}

mod account_state;
mod audit;
mod audit_log;
mod constants;
mod env;
mod journal;
mod periods;
mod postgres_config;
mod reads;
mod store;
mod store_metrics;

pub use postgres_config::PostgresConfig;
pub use store::PostgresStore;
pub use store_metrics::StoreMetrics;

#[cfg(test)]
mod tests;
