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

mod account_state;
mod audit;
mod audit_log;
mod constants;
mod journal;
mod periods;
mod reads;
mod store;

pub use store::PostgresStore;

#[cfg(test)]
mod tests;
