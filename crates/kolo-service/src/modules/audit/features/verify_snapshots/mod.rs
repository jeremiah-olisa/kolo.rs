//! `audit.verify_snapshots`: read-only drift report over stored balances.

pub mod command;
pub mod handler;
pub mod mapper;
pub mod response;
pub mod snapshot_drift_view;
pub mod validator;

#[cfg(test)]
mod tests;

pub use command::VerifySnapshotsCommand;
pub use response::SnapshotVerificationResponse;
