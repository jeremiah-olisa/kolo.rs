//! Journal entries module.
//!
//! `record_entry` lands at Day 3. This module intentionally registers no
//! actions yet: a placeholder that pretends to persist a journal entry would
//! violate the append-only, hash-chained journal invariant.

use crate::Ledger;

/// Registers every journal-entry action with the ledger.
pub struct JournalEntriesModule;

impl JournalEntriesModule {
    pub fn register(_ledger: &mut Ledger) {
        // Intentionally empty: record_entry lands at Day 3.
    }
}

impl crate::modules::Module for JournalEntriesModule {
    fn register(ledger: &mut Ledger) {
        JournalEntriesModule::register(ledger);
    }
}
