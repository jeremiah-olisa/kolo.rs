//! OpenAPI 3.1 contract generated from the operation registry.
//!
//! The document is derived from [`kolo_service::Ledger::operations`], so
//! registering an action changes the contract. `tests/openapi.rs` fails when
//! the committed `openapi.json` drifts from this generator.

mod components;
mod document;
mod error_responses;
mod health_path;
mod info;
mod operation_kind;
mod operation_path;
mod paths;
mod references;
mod servers;
mod tags;

pub use document::document;
