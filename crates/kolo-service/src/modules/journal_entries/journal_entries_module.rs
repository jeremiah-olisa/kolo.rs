//! Registration for the journal-entries module.

use crate::modules::Module;
use crate::Ledger;

use super::features::get_entry_reference::EntryReferenceQuery;
use super::features::get_next_sequence::NextSequenceQuery;
use super::features::record_entry::RecordEntryCommand;
use super::features::reverse_entry::ReverseEntryCommand;
use super::features::validate_entry::ValidateEntryCommand;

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

impl Module for JournalEntriesModule {
    fn register(ledger: &mut Ledger) {
        JournalEntriesModule::register(ledger);
    }
}
