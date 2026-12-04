//! Deterministic 10,000-operation differential replay between the C# ledger
//! oracle and the Rust service. See `README.md` for scope and exclusions.

pub mod app;
pub mod command;
pub mod compare;
pub mod compare_reports;
pub mod constants;
pub mod error;
pub mod replay;
pub mod reports;
pub mod rng;
pub mod script;
pub mod store;

pub use app::run;
pub use command::Command;
pub use error::DiffError;
