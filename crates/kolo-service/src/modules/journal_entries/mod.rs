//! Journal entries module.
//!
//! `record_entry` is the write gate: it allocates the tenant sequence, computes
//! authoritative before/after balances, links the hash chain and inserts the
//! entry and lines in one transaction. Later actions build on it.

pub mod features;

use crate::Ledger;

pub use self::features::record_entry::RecordEntryCommand;

/// Registers every journal-entry action with the ledger.
pub struct JournalEntriesModule;

impl JournalEntriesModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<RecordEntryCommand>();
    }
}

impl crate::modules::Module for JournalEntriesModule {
    fn register(ledger: &mut Ledger) {
        JournalEntriesModule::register(ledger);
    }
}
