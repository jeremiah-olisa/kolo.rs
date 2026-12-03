//! The modular monolith. One registry, one dispatcher, modules inside.

mod constants;
mod ledger;
pub mod modules;
pub mod v2;
mod wiring;

pub use ledger::Ledger;
pub use wiring::{default_ledger, feature_warnings};
