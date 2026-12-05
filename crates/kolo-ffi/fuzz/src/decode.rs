//! Direct decoder probes.
//!
//! The C ABI only reaches its JSON decoders after a successful `kolo_init`
//! (which needs a live Postgres). To exercise the 27 decoders with no database,
//! this module deserializes the *exact* request types the registered handlers
//! use. A panic here is a real finding: it is the same `Deserialize` impl the
//! boundary would call.

use serde::de::DeserializeOwned;

use kolo_service::modules::accounts::features::create_account::CreateAccountCommand;
use kolo_service::modules::accounts::features::get_account_balance::GetAccountBalanceQuery;
use kolo_service::modules::accounts::features::get_balance::GetBalanceCommand;
use kolo_service::modules::accounts::features::get_book_balance::GetBookBalanceQuery;
use kolo_service::modules::accounts::features::list_accounts::ListAccountsQuery;
use kolo_service::modules::accounts::features::update_account::UpdateAccountCommand;
use kolo_service::modules::audit::features::verify_chain::VerifyChainCommand;
use kolo_service::modules::audit::features::verify_integrity::VerifyIntegrityCommand;
use kolo_service::modules::books::features::create::CreateBookCommand;
use kolo_service::modules::books::features::get_reconcile::ReconcileBooksQuery;
use kolo_service::modules::books::features::list::ListBooksQuery;
use kolo_service::modules::closing::features::close_period::ClosePeriodCommand;
use kolo_service::modules::journal_entries::features::get_entry_reference::EntryReferenceQuery;
use kolo_service::modules::journal_entries::features::get_next_sequence::NextSequenceQuery;
use kolo_service::modules::journal_entries::features::record_entry::RecordEntryCommand;
use kolo_service::modules::journal_entries::features::reverse_entry::ReverseEntryCommand;
use kolo_service::modules::journal_entries::features::validate_entry::ValidateEntryCommand;
use kolo_service::modules::periods::features::ensure::EnsurePeriodCommand;
use kolo_service::modules::periods::features::ensure_future::EnsureFuturePeriodsCommand;
use kolo_service::modules::periods::features::get_is_locked::IsLockedQuery;
use kolo_service::modules::periods::features::lock::LockPeriodCommand;
use kolo_service::modules::periods::features::unlock::UnlockPeriodCommand;
use kolo_service::modules::reporting::features::export_csv::ExportCsvQuery;
use kolo_service::modules::reporting::features::get_entry_detail::EntryDetailQuery;
use kolo_service::modules::reporting::features::get_general_ledger::GeneralLedgerQuery;
use kolo_service::modules::reporting::features::get_trial_balance::TrialBalanceQuery;
use kolo_service::modules::reporting::features::list_journal_entries::ListJournalEntriesQuery;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// The operation name is registered and the payload deserialized.
    Accepted,
    /// The operation name is registered and the payload was rejected.
    Rejected,
    /// The payload is not UTF-8, so no decoder can see it.
    NonUtf8,
    /// The operation name is not one of the 27.
    Unknown,
    /// `Deserialize` panicked. This is a finding.
    Panic,
}

pub fn probe(operation: &str, payload: &[u8]) -> Probe {
    let Ok(text) = std::str::from_utf8(payload) else {
        return Probe::NonUtf8;
    };
    match operation {
        "accounts.create_account" => typed::<CreateAccountCommand>(text),
        "accounts.get_balance" => typed::<GetBalanceCommand>(text),
        "accounts.get_account_balance" => typed::<GetAccountBalanceQuery>(text),
        "accounts.get_book_balance" => typed::<GetBookBalanceQuery>(text),
        "accounts.update_account" => typed::<UpdateAccountCommand>(text),
        "accounts.list_accounts" => typed::<ListAccountsQuery>(text),
        "books.create" => typed::<CreateBookCommand>(text),
        "books.list" => typed::<ListBooksQuery>(text),
        "books.reconcile" => typed::<ReconcileBooksQuery>(text),
        "journal.record_entry" => typed::<RecordEntryCommand>(text),
        "journal.reverse_entry" => typed::<ReverseEntryCommand>(text),
        "journal.next_sequence_number" => typed::<NextSequenceQuery>(text),
        "journal.entry_reference" => typed::<EntryReferenceQuery>(text),
        "journal.validate_entry" => typed::<ValidateEntryCommand>(text),
        "periods.ensure" => typed::<EnsurePeriodCommand>(text),
        "periods.ensure_future" => typed::<EnsureFuturePeriodsCommand>(text),
        "periods.lock" => typed::<LockPeriodCommand>(text),
        "periods.unlock" => typed::<UnlockPeriodCommand>(text),
        "periods.is_locked" => typed::<IsLockedQuery>(text),
        "closing.close_period" => typed::<ClosePeriodCommand>(text),
        "reporting.list_journal_entries" => typed::<ListJournalEntriesQuery>(text),
        "reporting.journal_entry_detail" => typed::<EntryDetailQuery>(text),
        "reporting.general_ledger" => typed::<GeneralLedgerQuery>(text),
        "reporting.trial_balance" => typed::<TrialBalanceQuery>(text),
        "reporting.export_csv" => typed::<ExportCsvQuery>(text),
        "audit.verify_chain" => typed::<VerifyChainCommand>(text),
        "audit.verify_integrity" => typed::<VerifyIntegrityCommand>(text),
        _ => Probe::Unknown,
    }
}

fn typed<T: DeserializeOwned>(text: &str) -> Probe {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        serde_json::from_str::<T>(text)
    })) {
        Ok(Ok(_)) => Probe::Accepted,
        Ok(Err(_)) => Probe::Rejected,
        Err(_) => Probe::Panic,
    }
}

/// Would the ABI's first `serde_json::Value` parse accept this payload?
/// A payload that fails here is rejected before any handler or store is
/// reached, which makes it safe to execute with a live ledger.
pub fn value_parses(payload: &[u8]) -> bool {
    std::str::from_utf8(payload)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .is_some()
}
