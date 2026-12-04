//! axum transport for Kolo.Ledger.
//!
//! This crate is a thin door. Every operation request is handed to
//! [`kolo_service::Ledger::call`]; routes never reach the store, SQL, clock or
//! hash logic. Tenant scope is carried by the [`kolo_core::ActionContext`]
//! principal and is never read from an HTTP body.

mod api_error;
mod app_state;
mod auth_config;
mod claims;
mod constants;
mod health;
pub mod openapi;
mod router;

pub use auth_config::AuthConfig;
pub use constants::{CLAIM_EXP, CLAIM_ORG, CLAIM_PERMISSIONS, CLAIM_SUB};
pub use router::{build_context, router, router_with_auth};

#[cfg(test)]
mod tests;
