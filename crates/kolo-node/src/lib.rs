//! Native Node.js binding for the Kolo ledger.
//!
//! This crate is deliberately standalone: it declares an empty `[workspace]`
//! so the main `kolo.rs` workspace (packaged by a separate stream) is not
//! touched. It depends on the same core, service, Postgres adapter and context
//! builder the HTTP server uses, so both doors execute one dispatcher.
//!
//! Every exported async function runs on napi-rs' Tokio runtime. No Rust work
//! is executed on the JavaScript thread, so the Node event loop is never
//! blocked.

mod audit_sink;
mod config;
mod ledger;

pub use config::KoloConfig;
pub use ledger::KoloLedger;

use napi_derive::napi;

/// The binding version, useful for diagnostics from JavaScript.
#[napi]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}
