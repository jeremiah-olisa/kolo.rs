use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;

use std::collections::BTreeMap;

use crate::audit::AuditReport;
use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
use crate::reads::{
    AccountRow, BalanceQuery, BalanceReading, BalanceSnapshot, BookRow, GeneralLedgerRow,
    JournalEntryReferenceInfo, JournalPage, JournalPageRequest, ReconciliationReport,
    TrialBalanceRow,
};
use crate::records::{Account, AuditEvent, JournalEntryV3, NewAccount, Principal};
use crate::KoloError;

/// Resolves the HMAC key for a signature version. v3 stores a key id on the
/// entry so rotation does not invalidate history.
pub trait HashKeyProvider: Send + Sync {
    fn resolve(&self, key_id: Option<&str>) -> Result<(Option<String>, Vec<u8>), KoloError>;
}

/// Deterministic provider for tests and single-key deployments.
#[derive(Clone, Debug)]
pub struct StaticHashKeyProvider {
    pub key_id: Option<String>,
    pub key: Vec<u8>,
}

impl StaticHashKeyProvider {
    pub fn new(key_id: Option<String>, key: Vec<u8>) -> Self {
        Self { key_id, key }
    }

    pub fn dev() -> Self {
        Self {
            key_id: Some("dev-key".to_owned()),
            key: b"kolo-dev-key-32-bytes-long-000000".to_vec(),
        }
    }
}

/// Key ring for rotated histories: `key_id -> key`. A missing id is an error,
/// never a fallback to the current key.
#[derive(Clone, Debug, Default)]
pub struct MapHashKeyProvider {
    pub keys: BTreeMap<String, Vec<u8>>,
    pub default_id: Option<String>,
}

impl MapHashKeyProvider {
    pub fn new(keys: BTreeMap<String, Vec<u8>>, default_id: Option<String>) -> Self {
        Self { keys, default_id }
    }
}

impl HashKeyProvider for MapHashKeyProvider {
    fn resolve(&self, key_id: Option<&str>) -> Result<(Option<String>, Vec<u8>), KoloError> {
        let id = key_id.or(self.default_id.as_deref()).ok_or_else(|| {
            KoloError::Config("no key id supplied and no default key configured".to_owned())
        })?;
        let key = self.keys.get(id).cloned().ok_or_else(|| {
            KoloError::Config(format!("no HMAC key configured for key id {id:?}"))
        })?;
        Ok((Some(id.to_owned()), key))
    }
}

impl HashKeyProvider for StaticHashKeyProvider {
    fn resolve(&self, key_id: Option<&str>) -> Result<(Option<String>, Vec<u8>), KoloError> {
        if let (Some(expected), Some(requested)) = (self.key_id.as_deref(), key_id) {
            if expected != requested {
                return Err(KoloError::Config(format!(
                    "no HMAC key configured for key id {requested:?}"
                )));
            }
        }
        Ok((self.key_id.clone(), self.key.clone()))
    }
}

/// One line supplied to the write path. IDs and balances are assigned by the
/// store inside the transaction, never by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewJournalLine {
    pub account_id: LedgerId,
    pub amount: Money,
    pub is_debit: bool,
    pub currency: String,
    pub description: Option<String>,
    pub metadata_json: Option<String>,
}

/// A validated posting request. `organisation_id` comes from `Principal`;
/// `sequence_number`, `previous_hash`, `created_at` and every balance are
/// assigned by the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewJournalEntry {
    pub organisation_id: Option<LedgerId>,
    pub book_id: LedgerId,
    pub reference: String,
    pub description: String,
    pub entry_date: Timestamp,
    pub created_at: Timestamp,
    pub source: String,
    pub created_by_user_id: String,
    pub created_by_user_name: Option<String>,
    pub correlation_id: Option<String>,
    pub request_ip: Option<String>,
    pub user_agent: Option<String>,
    pub metadata: Option<BTreeMap<String, String>>,
    pub approved_by_user_id: Option<String>,
    pub approved_at: Option<Timestamp>,
    pub key_id: Option<String>,
    pub lines: Vec<NewJournalLine>,
    pub is_reversal: bool,
    pub reversed_entry_id: Option<LedgerId>,
    pub reversal_reason: Option<String>,
    /// Mirrors C# `LedgerOptions.AllowPostingToSystemAccounts`. When false the
    /// store refuses a request whose lines touch a shared system account.
    pub allow_system_accounts: bool,
}

/// Write-side journal port. `record_entry` must be atomic: sequence
/// allocation, authoritative balance lookup, hash computation, entry insert
/// and line inserts happen in one transaction. Providers retry sequence
/// conflicts; callers never see a partial entry.
#[async_trait]
pub trait JournalStore: Send + Sync {
    async fn record_entry(
        &self,
        request: NewJournalEntry,
        key: &[u8],
    ) -> Result<JournalEntryV3, KoloError>;
}

/// Read-only audit port. Both methods are pure over persisted rows; they never
/// repair a hash, balance or link.
/// Accounting-period control. `ensure` is idempotent; `close` is the only
/// operation that locks a period. Both are tenant-scoped.
#[async_trait]
pub trait PeriodStore: Send + Sync {
    async fn ensure_period(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        actor: &str,
    ) -> Result<(), KoloError>;

    async fn ensure_future_periods(
        &self,
        organisation_id: Option<LedgerId>,
        months_ahead: u32,
        actor: &str,
    ) -> Result<Vec<(i32, i32)>, KoloError>;

    async fn close_period(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        actor: &str,
    ) -> Result<bool, KoloError>;

    async fn is_period_locked(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
    ) -> Result<bool, KoloError>;

    async fn set_period_locked(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        locked: bool,
        actor: &str,
    ) -> Result<bool, KoloError>;

    async fn list_books(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<Vec<BookRow>, KoloError>;

    async fn create_book(
        &self,
        organisation_id: Option<LedgerId>,
        code: String,
        name: String,
        currency: String,
        actor: &str,
    ) -> Result<BookRow, KoloError>;
}

#[async_trait]
pub trait LedgerAuditStore: Send + Sync {
    async fn audit_chain(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<AuditReport, KoloError>;

    async fn audit_integrity(
        &self,
        organisation_id: Option<LedgerId>,
        keys: &dyn HashKeyProvider,
    ) -> Result<AuditReport, KoloError>;

    async fn audit_access_chain(
        &self,
        _organisation_id: Option<LedgerId>,
        _key: &[u8],
    ) -> Result<AuditReport, KoloError> {
        Ok(AuditReport::default())
    }
}

/// Wall clock. Handlers must receive time from this port, never call
/// `SystemTime::now` / `Utc::now` directly.
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

/// Identifier source. Day 1 replaces the scaffold implementation with UUIDv7
/// so IDs stay time-ordered; call sites already go through this port.
pub trait IdSource: Send + Sync {
    fn new_id(&self) -> LedgerId;
}

/// Authorization port. The organisation scope always comes from `Principal`.
pub trait Authz: Send + Sync {
    fn require(&self, principal: &Principal, permission: &str) -> Result<(), KoloError>;
}

/// Access/audit sink. `access_log=false` makes this a no-op at the
/// `ActionContext` boundary, not at each handler.
#[async_trait]
pub trait AuditSink: Send + Sync {
    async fn record(&self, event: AuditEvent) -> Result<(), KoloError>;
}

/// Storage port. Only provider crates implement this. `kolo-service` never
/// imports a database driver.
#[async_trait]
pub trait KoloStore: Send + Sync {
    async fn create_account(&self, new: NewAccount) -> Result<Account, KoloError>;

    #[allow(clippy::too_many_arguments)]
    async fn update_account(
        &self,
        _account_id: LedgerId,
        _organisation_id: Option<LedgerId>,
        _name: Option<String>,
        _metadata_json: Option<String>,
        _allow_negative_balance: Option<bool>,
        _allow_contra_normal_posting: Option<bool>,
        _minimum_balance: Option<crate::Money>,
        _clear_minimum_balance: bool,
        _updated_by_user_id: Option<String>,
    ) -> Result<(), KoloError> {
        Err(KoloError::Config("account update not supported".to_owned()))
    }
}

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

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let duration = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Timestamp::from_unix_nanos(duration.as_nanos() as i128)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FixedClock(pub Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// Scaffold ID source: monotonic, process-local, no randomness. Not UUIDv7.
/// Day 1 replaces this with a spec-compliant UUIDv7 source.
#[derive(Debug)]
pub struct MonotonicIdSource {
    prefix: [u8; 8],
    counter: AtomicU64,
}

impl Default for MonotonicIdSource {
    fn default() -> Self {
        // The prefix must be unique per *process*: the counter restarts at 1 in
        // every process, so a time-only prefix makes two doors started in the
        // same clock tick generate identical ids (a duplicate-key 500 on the
        // first write of each). RandomState is seeded from OS entropy, and the
        // pid plus the current instant make a collision between live processes
        // negligible even if the entropy source were degraded.
        use std::hash::{BuildHasher, Hasher};

        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        hasher.write_u128(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        Self {
            prefix: hasher.finish().to_le_bytes(),
            counter: AtomicU64::new(1),
        }
    }
}

impl IdSource for MonotonicIdSource {
    fn new_id(&self) -> LedgerId {
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&self.prefix);
        bytes[8..].copy_from_slice(&self.counter.fetch_add(1, Ordering::SeqCst).to_be_bytes());
        LedgerId::from_bytes(bytes)
    }
}

#[derive(Debug)]
pub struct FixedIdSource {
    next: Mutex<u64>,
}

impl Default for FixedIdSource {
    fn default() -> Self {
        Self {
            next: Mutex::new(1),
        }
    }
}

impl IdSource for FixedIdSource {
    fn new_id(&self) -> LedgerId {
        let value = {
            let mut next = self.next.lock().expect("id mutex poisoned");
            let value = *next;
            *next += 1;
            value
        };
        let mut bytes = [0u8; 16];
        bytes[8..].copy_from_slice(&value.to_be_bytes());
        LedgerId::from_bytes(bytes)
    }
}

/// Explicit allow-list authorization for tests and single-tenant embedding.
#[derive(Clone, Debug, Default)]
pub struct StaticAuthz {
    pub granted: BTreeSet<String>,
}

impl StaticAuthz {
    pub fn allow_all() -> Self {
        Self {
            granted: BTreeSet::new(),
        }
    }

    pub fn allow<I, S>(permissions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            granted: permissions.into_iter().map(Into::into).collect(),
        }
    }
}

impl Authz for StaticAuthz {
    fn require(&self, principal: &Principal, permission: &str) -> Result<(), KoloError> {
        if self.granted.is_empty() || principal.has_permission(permission) {
            Ok(())
        } else {
            Err(KoloError::PermissionDenied(permission.to_owned()))
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoopAuditSink;

#[async_trait]
impl AuditSink for NoopAuditSink {
    async fn record(&self, _event: AuditEvent) -> Result<(), KoloError> {
        Ok(())
    }
}

/// Deterministic in-memory audit sink for conformance and unit tests.
#[derive(Debug, Default)]
pub struct RecordingAuditSink {
    events: Mutex<Vec<AuditEvent>>,
}

impl RecordingAuditSink {
    pub fn events(&self) -> Vec<AuditEvent> {
        self.events.lock().expect("audit mutex poisoned").clone()
    }
}

#[async_trait]
impl AuditSink for RecordingAuditSink {
    async fn record(&self, event: AuditEvent) -> Result<(), KoloError> {
        self.events
            .lock()
            .map_err(|_| KoloError::Store("audit sink poisoned".into()))?
            .push(event);
        Ok(())
    }
}

pub fn actor(actor_id: LedgerId) -> Principal {
    Principal::new(actor_id, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_ids_are_nonzero_and_unique() {
        let source = MonotonicIdSource::default();
        let first = source.new_id();
        let second = source.new_id();
        assert!(!first.is_zero());
        assert!(!second.is_zero());
        assert_ne!(first, second);
        assert_eq!(first.to_string().len(), 36);
    }

    #[test]
    fn independent_id_sources_never_collide() {
        // Two doors are separate processes, each with its own source whose
        // counter starts at 1. A time-only prefix made their first ids equal,
        // which surfaced as duplicate-key 500s. Build two sources back to back
        // (the worst case for a clock-based prefix) and compare the sequences.
        let first = MonotonicIdSource::default();
        let second = MonotonicIdSource::default();

        let mut seen = std::collections::HashSet::new();
        for source in [&first, &second] {
            for _ in 0..64 {
                assert!(seen.insert(source.new_id()), "duplicate id across sources");
            }
        }
    }
}
