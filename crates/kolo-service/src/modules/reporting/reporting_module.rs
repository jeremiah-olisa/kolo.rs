//! Registration for the reporting module.

use crate::modules::Module;
use crate::Ledger;

use super::features::export_csv::ExportCsvQuery;
use super::features::get_entry_detail::EntryDetailQuery;
use super::features::get_general_ledger::GeneralLedgerQuery;
use super::features::get_trial_balance::TrialBalanceQuery;
use super::features::list_journal_entries::ListJournalEntriesQuery;

/// Registers the reporting read actions.
pub struct ReportingModule;

impl ReportingModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<ListJournalEntriesQuery>();
        ledger.register::<EntryDetailQuery>();
        ledger.register::<GeneralLedgerQuery>();
        ledger.register::<TrialBalanceQuery>();
        ledger.register::<ExportCsvQuery>();
    }
}

impl Module for ReportingModule {
    fn register(ledger: &mut Ledger) {
        ReportingModule::register(ledger);
    }
}
