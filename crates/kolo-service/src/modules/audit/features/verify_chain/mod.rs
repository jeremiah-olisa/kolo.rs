//! Verify the hash-linked access chain.

pub mod command;
pub mod handler;
mod verify_chain_command;

#[cfg(test)]
mod tests;

pub use command::VerifyChainCommand;
