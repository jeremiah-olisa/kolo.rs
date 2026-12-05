use crate::domain::{ids::LedgerId, time::Timestamp};
use crate::reads::{
    AccountRow, BalanceQuery, BalanceReading, BalanceSnapshot, GeneralLedgerRow,
    JournalEntryReferenceInfo, JournalPage, JournalPageRequest, ReconciliationReport,
    SnapshotScanRequest, SnapshotVerificationReport, TrialBalanceRow,
};
use crate::records::JournalEntryV3;
use crate::KoloError;
use async_trait::async_trait;

/// Read-side port. Providers implement both this and [`KoloStore`]; keeping
/// them separate lets the write surface stay tiny and auditable.
#[async_trait]
pub trait LedgerReadStore: Send + Sync {
    /// Balance via `Authoritative` or `Snapshot` mode. Snapshot mode must fall
    /// back to authoritative when a safe prefix is unavailable.
    async fn read_balance(&self, query: BalanceQuery) -> Result<BalanceReading, KoloError>;

    /// Filtered, keyset-paginated journal entries. The default order and cursor
    /// shape stay byte-compatible with the C# 0.3.1 client.
    async fn list_journal_entries(
        &self,
        request: JournalPageRequest,
    ) -> Result<JournalPage<JournalEntryV3>, KoloError>;

    /// Upsert an immutable prefix. Snapshots are derived data: callers may
    /// discard a drifted row, never rewrite ledger history.
    async fn upsert_balance_snapshot(&self, snapshot: BalanceSnapshot) -> Result<(), KoloError>;

    /// Compare stored snapshot prefixes with a full authoritative recompute.
    ///
    /// Read-only: the provider reports drift and never repairs it. Providers
    /// that do not keep snapshots reject the request rather than pretending a
    /// clean scan.
    async fn verify_snapshots(
        &self,
        _request: SnapshotScanRequest,
    ) -> Result<SnapshotVerificationReport, KoloError> {
        Err(KoloError::Config(
            "snapshot verification is not supported by this store".to_owned(),
        ))
    }

    /// Load one entry with its lines.
    async fn get_journal_entry(
        &self,
        _organisation_id: Option<LedgerId>,
        _entry_id: LedgerId,
    ) -> Result<Option<JournalEntryV3>, KoloError> {
        Ok(None)
    }

    /// Trial balance per account for a tenant, optionally scoped to a book and a
    /// period. `period` is `[start, end)` in UTC; `None` is all-time.
    async fn trial_balance(
        &self,
        _organisation_id: Option<LedgerId>,
        _book_id: Option<LedgerId>,
        _period: Option<(Timestamp, Timestamp)>,
    ) -> Result<Vec<TrialBalanceRow>, KoloError> {
        Ok(Vec::new())
    }

    /// Chart of accounts for a tenant. `metadata_filter` is a JSON object that
    /// the account's metadata must contain (`@>`), matching the C#
    /// `EF.Functions.JsonContains` filter.
    async fn list_accounts(
        &self,
        _organisation_id: Option<LedgerId>,
        _metadata_filter: Option<&str>,
    ) -> Result<Vec<AccountRow>, KoloError> {
        Ok(Vec::new())
    }

    async fn next_sequence_number(
        &self,
        _organisation_id: Option<LedgerId>,
    ) -> Result<i64, KoloError> {
        Ok(1)
    }

    async fn general_ledger(
        &self,
        _organisation_id: Option<LedgerId>,
        _account_id: LedgerId,
        _book_id: Option<LedgerId>,
        _from_sequence: Option<i64>,
        _to_sequence: Option<i64>,
    ) -> Result<Vec<GeneralLedgerRow>, KoloError> {
        Ok(Vec::new())
    }

    async fn entry_reference(
        &self,
        _organisation_id: Option<LedgerId>,
        _reference: &str,
    ) -> Result<Option<JournalEntryReferenceInfo>, KoloError> {
        Ok(None)
    }

    async fn reconcile_books(
        &self,
        _organisation_id: Option<LedgerId>,
        _source_book_id: LedgerId,
        _target_book_id: LedgerId,
    ) -> Result<ReconciliationReport, KoloError> {
        Err(KoloError::Config(
            "book reconciliation not supported".to_owned(),
        ))
    }
}
