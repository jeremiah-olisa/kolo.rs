//! Verify ledger integrity against the signed hash chain.

pub mod command;
pub mod handler;
mod verify_integrity_command;

#[cfg(test)]
mod tests;

pub use command::VerifyIntegrityCommand;
