//! Journal entries module.
//!
//! `record_entry` is the write gate: it allocates the tenant sequence, computes
//! authoritative before/after balances, links the hash chain and inserts the
//! entry and lines in one transaction. Later actions build on it.

pub mod features;

use crate::Ledger;

pub use self::features::get_entry_reference::EntryReferenceQuery;
pub use self::features::get_next_sequence::NextSequenceQuery;
pub use self::features::record_entry::RecordEntryCommand;
pub use self::features::reverse_entry::ReverseEntryCommand;
pub use self::features::validate_entry::ValidateEntryCommand;

/// Registers every journal-entry action with the ledger.
pub struct JournalEntriesModule;

impl JournalEntriesModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<NextSequenceQuery>();
        ledger.register::<EntryReferenceQuery>();
        ledger.register::<RecordEntryCommand>();
        ledger.register::<ReverseEntryCommand>();
        ledger.register::<ValidateEntryCommand>();
    }
}

impl crate::modules::Module for JournalEntriesModule {
    fn register(ledger: &mut Ledger) {
        JournalEntriesModule::register(ledger);
    }
}
