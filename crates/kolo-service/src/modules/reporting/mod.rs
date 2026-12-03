//! Reporting module: one uniform read facade over the v1 dispatcher.

pub mod features;

use crate::Ledger;

use self::features::list_journal_entries::ListJournalEntriesQuery;

/// Registers the reporting read actions.
pub struct ReportingModule;

impl ReportingModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<ListJournalEntriesQuery>();
    }
}

impl crate::modules::Module for ReportingModule {
    fn register(ledger: &mut Ledger) {
        ReportingModule::register(ledger);
    }
}
