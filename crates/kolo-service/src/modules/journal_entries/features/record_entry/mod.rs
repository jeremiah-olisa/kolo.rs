//! Record-entry action: the only write path for the hash-chained journal.

pub mod command;
mod constants;
pub mod handler;
pub mod record_entry_line;
pub mod validated_entry;
pub mod validated_line;
pub mod validator;

#[cfg(test)]
mod tests;

pub use command::{RecordEntryCommand, RecordEntryLine};
