//! Record-entry action: the only write path for the hash-chained journal.

pub mod command;
pub mod handler;
pub mod validator;

#[cfg(test)]
mod tests;

pub use command::{RecordEntryCommand, RecordEntryLine};
