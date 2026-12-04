//! PostgreSQL adapter for [`kolo_core::ports::KoloStore`].
//!
//! This crate is the only workspace crate allowed to import `sqlx` or name
//! PostgreSQL types. The schema name is validated before it is interpolated
//! into SQL; every user value is bound as a query parameter.
//!
//! Migrations live in this crate under `migrations/`. They are applied
//! separately with `psql -f` (or `scripts/docker-migrate.sh`); the files carry
//! their own transaction control, so `sqlx migrate` is not used. This adapter
//! does not run them implicitly.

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
