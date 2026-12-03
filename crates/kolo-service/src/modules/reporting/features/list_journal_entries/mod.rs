//! Uniform read surface: filtered, keyset-paginated journal entries.
//!
//! This action deliberately reuses the C#-compatible `JournalPageRequest`
//! filter/cursor shape. New predicates (book, sequence, reversal, currency) are
//! additive; old clients keep working unchanged.

pub mod command;
pub mod handler;

#[cfg(test)]
mod tests;

pub use command::ListJournalEntriesQuery;
