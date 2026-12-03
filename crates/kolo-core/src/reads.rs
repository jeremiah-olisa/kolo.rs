//! Read-side contracts: fast balances, filtering and keyset pagination.
//!
//! The C# 0.3.1 read path stays available (`BalanceMode::Authoritative`) so
//! existing clients keep their exact semantics. The new path is opt-in per
//! request and is built for MEDICI-scale datasets:
//!
//! ```text
//! current balance = snapshot(through_sequence N)
//!                 + delta(lines with sequence > N)
//! ```
//!
//! A snapshot is sound only because the journal is append-only and
//! `SequenceNumber` is monotonic per tenant. It answers **current** balances
//! only: `EntryDate` is caller-supplied and backdatable, so as-of-date reads
//! stay live SQL. The write path (`BalanceGuard`) must always use
//! [`BalanceMode::Authoritative`] inside its `SERIALIZABLE` transaction.
//!
//! This module is pure: no SQL, no I/O, no clock. The provider implements
//! [`crate::ports::LedgerReadStore`].

use std::collections::BTreeSet;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};

use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
use crate::records::AccountType;
use crate::{KoloError, MAX_PAGE_SIZE};

/// Which source answers a balance read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BalanceMode {
    /// Existing C# semantics: aggregate every line inside the transaction.
    Authoritative,
    /// Snapshot + delta. Falls back to authoritative when no snapshot or when
    /// the query is not snapshot-safe (no book, or an as-of date is requested).
    #[default]
    Snapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceQuery {
    pub organisation_id: Option<LedgerId>,
    /// `None` aggregates every book (authoritative path only).
    pub book_id: Option<LedgerId>,
    pub account_id: LedgerId,
    /// Inclusive chain prefix. `None` means the tenant's current head.
    pub through_sequence: Option<i64>,
    pub mode: BalanceMode,
}

impl BalanceQuery {
    pub fn authoritative(
        organisation_id: Option<LedgerId>,
        book_id: Option<LedgerId>,
        account_id: LedgerId,
    ) -> Self {
        Self {
            organisation_id,
            book_id,
            account_id,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        }
    }

    pub fn snapshot(
        organisation_id: Option<LedgerId>,
        book_id: LedgerId,
        account_id: LedgerId,
    ) -> Self {
        Self {
            organisation_id,
            book_id: Some(book_id),
            account_id,
            through_sequence: None,
            mode: BalanceMode::Snapshot,
        }
    }

    /// Snapshot reads require a book and a forward-only sequence prefix.
    pub fn is_snapshot_safe(&self) -> bool {
        self.mode == BalanceMode::Snapshot && self.book_id.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BalanceSource {
    Authoritative,
    Snapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceReading {
    pub account_id: LedgerId,
    pub account_type: AccountType,
    /// Inclusive sequence prefix the reading represents.
    pub through_sequence: i64,
    /// Net movement, debit-positive. This is what a snapshot stores.
    pub net_debit_positive: Money,
    /// Natural balance for the account type (credit-normal accounts flipped).
    pub natural_balance: Money,
    pub source: BalanceSource,
    /// Sequence of the snapshot used, if any.
    pub snapshot_sequence: Option<i64>,
    /// Lines summed after the snapshot (0 when the authoritative path ran).
    pub delta_lines: u64,
}

/// One immutable snapshot prefix. `chain_hash` anchors the snapshot to the
/// hash chain at `through_sequence` so drift can be detected, never repaired.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceSnapshot {
    pub organisation_id: Option<LedgerId>,
    pub book_id: LedgerId,
    pub account_id: LedgerId,
    pub through_sequence: i64,
    pub net_debit_positive: Money,
    pub chain_hash: String,
}

/// One signed line movement used by the pure snapshot arithmetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceDelta {
    pub sequence_number: i64,
    pub amount: Money,
    pub is_debit: bool,
}

impl BalanceDelta {
    pub fn signed(self) -> Result<Money, KoloError> {
        if self.is_debit {
            Ok(self.amount)
        } else {
            self.amount.negate()
        }
    }
}

/// Apply a snapshot prefix plus its tail. Never mutates or repairs anything.
pub fn balance_from_snapshot(
    snapshot: Option<(i64, Money)>,
    deltas: &[BalanceDelta],
) -> Result<(Money, Option<i64>, u64), KoloError> {
    let (mut net, snapshot_sequence) = match snapshot {
        Some((sequence, balance)) => (balance, Some(sequence)),
        None => (Money::from_units(0, Money::DEFAULT_SCALE), None),
    };

    for delta in deltas {
        net = net.checked_add(delta.signed()?)?;
    }

    Ok((net, snapshot_sequence, deltas.len() as u64))
}

/// Convert a debit-positive net into the account's natural balance direction.
pub fn natural_balance(
    account_type: AccountType,
    net_debit_positive: Money,
) -> Result<Money, KoloError> {
    match account_type {
        AccountType::Asset | AccountType::Expense => Ok(net_debit_positive),
        AccountType::Liability | AccountType::Equity | AccountType::Revenue => {
            net_debit_positive.negate()
        }
    }
}

/// Filter object for the uniform read surface. Extends the C# filter with
/// book, sequence, reversal and currency predicates; every field is additive
/// so old clients keep working.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalFilter {
    pub organisation_id: Option<LedgerId>,
    #[serde(default)]
    pub book_ids: Vec<LedgerId>,
    #[serde(default)]
    pub account_ids: Vec<LedgerId>,
    #[serde(default)]
    pub account_codes: Vec<String>,
    pub date_from: Option<Timestamp>,
    pub date_to: Option<Timestamp>,
    pub sequence_from: Option<i64>,
    pub sequence_to: Option<i64>,
    pub source: Option<String>,
    pub reference_contains: Option<String>,
    pub created_by_user_id: Option<String>,
    pub is_reversal: Option<bool>,
    pub currency: Option<String>,
    /// Day-6 metadata predicates; the jsonb/GIN index lands with the column.
    pub metadata_key: Option<String>,
    pub metadata_value: Option<String>,
}

impl JournalFilter {
    /// Deterministic, allocation-free invariant check used before SQL runs.
    pub fn validate(&self) -> Result<(), KoloError> {
        if let (Some(from), Some(to)) = (self.date_from, self.date_to) {
            if from > to {
                return Err(KoloError::Validation(
                    "date_from must be <= date_to".to_owned(),
                ));
            }
        }
        if let (Some(from), Some(to)) = (self.sequence_from, self.sequence_to) {
            if from > to {
                return Err(KoloError::Validation(
                    "sequence_from must be <= sequence_to".to_owned(),
                ));
            }
        }
        if self
            .reference_contains
            .as_ref()
            .is_some_and(|value| value.len() > 255)
        {
            return Err(KoloError::Validation(
                "reference filter is too long".to_owned(),
            ));
        }
        if !self.account_codes.is_empty() && !self.account_ids.is_empty() {
            return Err(KoloError::Validation(
                "use account_ids or account_codes, not both".to_owned(),
            ));
        }
        if self.metadata_value.is_some() && self.metadata_key.is_none() {
            return Err(KoloError::Validation(
                "metadata_value requires metadata_key".to_owned(),
            ));
        }
        Ok(())
    }

    pub fn distinct_accounts(&self) -> BTreeSet<LedgerId> {
        self.account_ids.iter().copied().collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalSortField {
    #[default]
    EntryDate,
    SequenceNumber,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Ascending,
    #[default]
    Descending,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalPageRequest {
    pub filter: JournalFilter,
    #[serde(default)]
    pub sort: JournalSortField,
    #[serde(default)]
    pub direction: SortDirection,
    #[serde(default = "default_page_size")]
    pub page_size: usize,
    pub reference_cursor: Option<String>,
}

impl JournalPageRequest {
    pub fn capped_page_size(&self) -> usize {
        self.page_size.clamp(1, MAX_PAGE_SIZE)
    }

    pub fn cursor(&self) -> Result<Option<JournalCursor>, KoloError> {
        JournalCursor::decode(self.reference_cursor.as_deref())
    }
}

fn default_page_size() -> usize {
    20
}

/// Byte-compatible with C# `JournalEntryReference`:
/// `Convert.ToBase64String(JsonSerializer.Serialize(new { EntryDate, SequenceNumber }))`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalCursor {
    #[serde(rename = "EntryDate")]
    pub entry_date: String,
    #[serde(rename = "SequenceNumber")]
    pub sequence_number: i64,
}

impl JournalCursor {
    pub fn new(entry_date: Timestamp, sequence_number: i64) -> Self {
        Self {
            entry_date: entry_date.format_dotnet_o(),
            sequence_number,
        }
    }

    pub fn encode(&self) -> Result<String, KoloError> {
        let json = serde_json::to_vec(self)?;
        Ok(BASE64.encode(json))
    }

    pub fn decode(value: Option<&str>) -> Result<Option<Self>, KoloError> {
        let Some(value) = value else {
            return Ok(None);
        };
        if value.is_empty() {
            return Ok(None);
        }
        let bytes = BASE64
            .decode(value)
            .map_err(|_| KoloError::Validation("invalid reference cursor".to_owned()))?;
        let cursor = serde_json::from_slice(&bytes)
            .map_err(|_| KoloError::Validation("invalid reference cursor".to_owned()))?;
        Ok(Some(cursor))
    }

    /// Parse the cursor's .NET "O" timestamp back into a [`Timestamp`].
    pub fn entry_timestamp(&self) -> Result<Timestamp, KoloError> {
        Timestamp::parse_dotnet_o(&self.entry_date)
            .map_err(|_| KoloError::Validation("invalid cursor timestamp".to_owned()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralLedgerRow {
    pub entry_id: LedgerId,
    pub sequence_number: i64,
    pub entry_date: Timestamp,
    pub reference: String,
    pub description: String,
    pub account_id: LedgerId,
    pub amount: Money,
    pub is_debit: bool,
    pub currency: String,
    pub balance_before: Money,
    pub balance_after: Money,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookRow {
    #[serde(with = "crate::records::serde_guid")]
    pub id: LedgerId,
    #[serde(with = "crate::records::serde_guid_opt")]
    pub organisation_id: Option<LedgerId>,
    pub name: String,
    pub code: String,
    pub currency: String,
    pub is_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRow {
    #[serde(with = "crate::records::serde_guid")]
    pub id: LedgerId,
    #[serde(with = "crate::records::serde_guid_opt")]
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub is_system: bool,
    /// Parent account for chart hierarchy, when one was set.
    #[serde(default, with = "crate::records::serde_guid_opt")]
    pub parent_account_id: Option<LedgerId>,
    /// Raw metadata JSON, so a filter can be applied without a second call.
    #[serde(default)]
    pub metadata_json: Option<String>,
    pub allow_negative_balance: bool,
    pub allow_contra_normal_posting: bool,
    #[serde(default)]
    pub minimum_balance: Option<Money>,
    #[serde(with = "crate::records::serde_timestamp")]
    pub created_at: Timestamp,
    #[serde(with = "crate::records::serde_timestamp")]
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntryReferenceInfo {
    #[serde(with = "crate::records::serde_guid")]
    pub entry_id: LedgerId,
    pub reference: String,
    pub is_reversal: bool,
    pub is_reversed: bool,
    #[serde(with = "crate::records::serde_guid_opt")]
    pub reversed_by_entry_id: Option<LedgerId>,
    #[serde(with = "crate::records::serde_timestamp")]
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconciliationDifference {
    #[serde(with = "crate::records::serde_guid")]
    pub account_id: LedgerId,
    pub source_amount: Money,
    pub target_amount: Money,
    pub difference: Money,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconciliationReport {
    #[serde(with = "crate::records::serde_guid")]
    pub source_book_id: LedgerId,
    #[serde(with = "crate::records::serde_guid")]
    pub target_book_id: LedgerId,
    pub differences: Vec<ReconciliationDifference>,
    pub total_difference: Money,
    pub is_balanced: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialBalanceRow {
    pub account_id: LedgerId,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    pub debit: Money,
    pub credit: Money,
    pub balance: Money,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalPage<T> {
    pub items: Vec<T>,
    pub total_count: usize,
    pub page_size: usize,
    pub has_previous: bool,
    pub has_next: bool,
    pub next_reference: Option<String>,
    pub previous_reference: Option<String>,
}

impl<T> JournalPage<T> {
    pub fn empty(page_size: usize) -> Self {
        Self {
            items: Vec::new(),
            total_count: 0,
            page_size,
            has_previous: false,
            has_next: false,
            next_reference: None,
            previous_reference: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn money(value: &str) -> Money {
        value.parse().expect("valid money")
    }

    #[test]
    fn snapshot_plus_delta_is_exactly_the_full_sum() {
        let snapshot = Some((10, money("100.00000000")));
        let deltas = [
            BalanceDelta {
                sequence_number: 11,
                amount: money("10.00000000"),
                is_debit: true,
            },
            BalanceDelta {
                sequence_number: 12,
                amount: money("3.00000000"),
                is_debit: false,
            },
        ];
        let (net, used, count) = balance_from_snapshot(snapshot, &deltas).unwrap();
        assert_eq!(net, money("107.00000000"));
        assert_eq!(used, Some(10));
        assert_eq!(count, 2);

        let (full, _, _) = balance_from_snapshot(None, &deltas).unwrap();
        assert_eq!(full, money("7.00000000"));
        assert_eq!(
            money("100.00000000").checked_add(full).unwrap(),
            money("107.00000000")
        );
    }

    #[test]
    fn credit_normal_accounts_flip_the_sign() {
        assert_eq!(
            natural_balance(AccountType::Asset, money("10.00")).unwrap(),
            money("10.00")
        );
        assert_eq!(
            natural_balance(AccountType::Liability, money("10.00")).unwrap(),
            money("-10.00")
        );
        assert_eq!(
            natural_balance(AccountType::Revenue, money("-10.00")).unwrap(),
            money("10.00")
        );
    }

    #[test]
    fn cursor_round_trips_and_matches_the_csharp_shape() {
        let cursor = JournalCursor::new(Timestamp::from_unix_nanos(0), 42);
        let encoded = cursor.encode().unwrap();
        let decoded = JournalCursor::decode(Some(&encoded)).unwrap().unwrap();
        assert_eq!(decoded, cursor);
        assert_eq!(decoded.sequence_number, 42);
        assert_eq!(decoded.entry_date, "1970-01-01T00:00:00.0000000Z");
        assert_eq!(
            cursor.entry_timestamp().unwrap(),
            Timestamp::from_unix_nanos(0)
        );
    }

    #[test]
    fn malformed_cursor_is_a_validation_error() {
        assert!(JournalCursor::decode(Some("not base64")).is_err());
        assert!(JournalCursor::decode(Some("")).unwrap().is_none());
    }

    #[test]
    fn filters_reject_inverted_ranges_and_ambiguous_accounts() {
        let filter = JournalFilter {
            sequence_from: Some(10),
            sequence_to: Some(9),
            ..JournalFilter::default()
        };
        assert!(filter.validate().is_err());

        let filter = JournalFilter {
            account_ids: vec![LedgerId::ZERO],
            account_codes: vec!["1000".to_owned()],
            ..JournalFilter::default()
        };
        assert!(filter.validate().is_err());

        let filter = JournalFilter {
            metadata_value: Some("x".to_owned()),
            ..JournalFilter::default()
        };
        assert!(filter.validate().is_err());
    }

    #[test]
    fn page_size_is_capped() {
        let request = JournalPageRequest {
            filter: JournalFilter::default(),
            sort: JournalSortField::EntryDate,
            direction: SortDirection::Descending,
            page_size: 10_000,
            reference_cursor: None,
        };
        assert_eq!(request.capped_page_size(), MAX_PAGE_SIZE);
    }
}
