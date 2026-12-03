//! Reporting module: one uniform read facade over the v1 dispatcher.

pub mod features;

use crate::Ledger;

use self::features::export_csv::ExportCsvQuery;
use self::features::get_entry_detail::EntryDetailQuery;
use self::features::get_general_ledger::GeneralLedgerQuery;
use self::features::get_trial_balance::TrialBalanceQuery;
use self::features::list_journal_entries::ListJournalEntriesQuery;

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

impl crate::modules::Module for ReportingModule {
    fn register(ledger: &mut Ledger) {
        ReportingModule::register(ledger);
    }
}
