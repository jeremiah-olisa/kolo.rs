//! Differential comparison subcommand.

pub mod audit_probe;
pub mod projection;
pub mod runner;
pub mod summary;

pub use runner::{run, CompareInput};
