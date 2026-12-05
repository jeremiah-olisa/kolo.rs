//! Authorization matrix, tenant isolation, and segregation-of-duties tests.
//!
//! Covers:
//! - T-AUTHZ-002..010: 9 permission sets x 28 operations matrix with `StaticAuthz::allow(["__token__"])`.
//!   Verifies fail-closed `PermissionDenied` before any store call when unauthorized,
//!   and non-`PermissionDenied` when authorized (including `finance.report.read` read-implies rules).
//! - T-AUTHZ-030..031: Forged `organisation_id` in JSON body is ignored; `Principal.organisation_id` is enforced.
//! - T-AUTHZ-040..044: segregation of duties, the policy-off path, and a custom approver permission.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kolo_core::audit::AuditReport;
use kolo_core::ports::{
    AuditSink, HashKeyProvider, JournalStore, KoloStore, LedgerAuditStore, LedgerReadStore,
    MonotonicIdSource, NewJournalEntry, NoopAuditSink, PeriodStore, StaticAuthz,
    StaticHashKeyProvider, SystemClock,
};
use kolo_core::reads::{
    AccountRow, BalanceQuery, BalanceReading, BalanceSnapshot, BalanceSource, BookRow,
    GeneralLedgerRow, JournalEntryReferenceInfo, JournalPage, JournalPageRequest,
    ReconciliationReport, SnapshotScanRequest, SnapshotVerificationReport, TrialBalanceRow,
};
use kolo_core::records::{
    Account, AccountType, JournalEntryV3, NewAccount, Principal, REALM_ACCOUNT_MANAGE,
    REALM_AUDIT_VIEW, REALM_JOURNAL_POST, REALM_JOURNAL_READ, REALM_JOURNAL_REVERSE,
    REALM_PERIOD_MANAGE, REALM_REPORT_READ,
};
use kolo_core::{ActionContext, KoloError, LedgerConfig, LedgerId, Money, Timestamp};
use kolo_service::{default_ledger, Ledger};
use serde_json::{json, Value};

const UUID_A: &str = "11111111-1111-1111-1111-111111111111";
const UUID_B: &str = "22222222-2222-2222-2222-222222222222";
const UUID_BOOK: &str = "33333333-3333-3333-3333-333333333333";

#[derive(Default)]
struct TrackingPorts {
    calls: AtomicUsize,
    recorded_accounts: Mutex<Vec<NewAccount>>,
    recorded_entries: Mutex<Vec<NewJournalEntry>>,
    recorded_queries: Mutex<Vec<JournalPageRequest>>,
}

impl TrackingPorts {
    fn count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn reset(&self) {
        self.calls.store(0, Ordering::SeqCst);
    }

    fn hit(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
    }
}

fn dummy_entry(org_id: Option<LedgerId>) -> JournalEntryV3 {
    JournalEntryV3 {
        id: Some(LedgerId::ZERO),
        hash: Some("00".repeat(32)),
        sequence_number: 1,
        reference: "REF-1".to_owned(),
        description: "test".to_owned(),
        previous_hash: "GENESIS".to_owned(),
        source: "API".to_owned(),
        is_reversal: false,
        signature_version: kolo_core::hash::SIGNATURE_VERSION.to_owned(),
        organisation_id: org_id,
        book_id: LedgerId::ZERO,
        key_id: Some("dev".to_owned()),
        created_by_user_id: LedgerId::ZERO.to_string(),
        created_by_user_name: None,
        approved_by_user_id: None,
        approved_at: None,
        reversed_entry_id: None,
        reversal_reason: None,
        correlation_id: None,
        request_ip: None,
        user_agent: None,
        entry_date: Timestamp::UNIX_EPOCH,
        created_at: Timestamp::UNIX_EPOCH,
        lines: Vec::new(),
        metadata: None,
    }
}

#[async_trait]
impl KoloStore for TrackingPorts {
    async fn create_account(&self, new: NewAccount) -> Result<Account, KoloError> {
        self.hit();
        let org_id = new.organisation_id;
        let new_code = new.code.clone();
        self.recorded_accounts
            .lock()
            .expect("mutex")
            .push(new.clone());
        Ok(Account {
            id: new.id,
            code: new.code,
            name: new.name,
            account_type: new.account_type,
            currency: new.currency,
            organisation_id: org_id,
            parent_account_id: new.parent_account_id,
            path: Some(format!("/{}/", new_code)),
            is_system: false,
            allow_negative_balance: new.allow_negative_balance,
            allow_contra_normal_posting: new.allow_contra_normal_posting,
            minimum_balance: new.minimum_balance,
            maximum_balance: new.maximum_balance,
            minimum_transaction_amount: new.minimum_transaction_amount,
            maximum_transaction_amount: new.maximum_transaction_amount,
            allowed_posting_sides: new.allowed_posting_sides,
            metadata_json: new.metadata_json,
            created_at: Timestamp::UNIX_EPOCH,
        })
    }

    async fn update_account(
        &self,
        _account_id: LedgerId,
        _organisation_id: Option<LedgerId>,
        _update: kolo_core::ports::AccountPolicyUpdate,
        _updated_by_user_id: Option<String>,
    ) -> Result<(), KoloError> {
        self.hit();
        Ok(())
    }
}

#[async_trait]
impl LedgerReadStore for TrackingPorts {
    async fn read_balance(&self, query: BalanceQuery) -> Result<BalanceReading, KoloError> {
        self.hit();
        Ok(BalanceReading {
            account_id: query.account_id,
            account_type: AccountType::Asset,
            through_sequence: 0,
            net_debit_positive: Money::from_units(0, 2),
            natural_balance: Money::from_units(0, 2),
            source: BalanceSource::Authoritative,
            snapshot_sequence: None,
            delta_lines: 0,
        })
    }

    async fn list_journal_entries(
        &self,
        request: JournalPageRequest,
    ) -> Result<JournalPage<JournalEntryV3>, KoloError> {
        self.hit();
        let page_size = request.capped_page_size();
        self.recorded_queries.lock().expect("mutex").push(request);
        Ok(JournalPage {
            items: Vec::new(),
            total_count: 0,
            page_size,
            has_previous: false,
            has_next: false,
            next_reference: None,
            previous_reference: None,
        })
    }

    async fn upsert_balance_snapshot(&self, _snapshot: BalanceSnapshot) -> Result<(), KoloError> {
        self.hit();
        Ok(())
    }

    async fn verify_snapshots(
        &self,
        _request: SnapshotScanRequest,
    ) -> Result<SnapshotVerificationReport, KoloError> {
        self.hit();
        Ok(SnapshotVerificationReport::empty())
    }

    async fn get_journal_entry(
        &self,
        organisation_id: Option<LedgerId>,
        _entry_id: LedgerId,
    ) -> Result<Option<JournalEntryV3>, KoloError> {
        self.hit();
        Ok(Some(dummy_entry(organisation_id)))
    }

    async fn trial_balance(
        &self,
        _organisation_id: Option<LedgerId>,
        _book_id: Option<LedgerId>,
        _period: Option<(Timestamp, Timestamp)>,
    ) -> Result<Vec<TrialBalanceRow>, KoloError> {
        self.hit();
        Ok(Vec::new())
    }

    async fn list_accounts(
        &self,
        _organisation_id: Option<LedgerId>,
        _metadata_filter: Option<&str>,
    ) -> Result<Vec<AccountRow>, KoloError> {
        self.hit();
        Ok(Vec::new())
    }

    async fn next_sequence_number(
        &self,
        _organisation_id: Option<LedgerId>,
    ) -> Result<i64, KoloError> {
        self.hit();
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
        self.hit();
        Ok(Vec::new())
    }

    async fn entry_reference(
        &self,
        _organisation_id: Option<LedgerId>,
        _reference: &str,
    ) -> Result<Option<JournalEntryReferenceInfo>, KoloError> {
        self.hit();
        Ok(None)
    }

    async fn reconcile_books(
        &self,
        _organisation_id: Option<LedgerId>,
        _source_book_id: LedgerId,
        _target_book_id: LedgerId,
    ) -> Result<ReconciliationReport, KoloError> {
        self.hit();
        Ok(ReconciliationReport {
            source_book_id: LedgerId::ZERO,
            target_book_id: LedgerId::ZERO,
            differences: Vec::new(),
            total_difference: Money::from_units(0, 2),
            is_balanced: true,
        })
    }
}

#[async_trait]
impl JournalStore for TrackingPorts {
    async fn record_entry(
        &self,
        request: NewJournalEntry,
        _key: &[u8],
    ) -> Result<JournalEntryV3, KoloError> {
        self.hit();
        let org_id = request.organisation_id;
        self.recorded_entries.lock().expect("mutex").push(request);
        Ok(dummy_entry(org_id))
    }
}

#[async_trait]
impl LedgerAuditStore for TrackingPorts {
    async fn audit_chain(
        &self,
        _organisation_id: Option<LedgerId>,
    ) -> Result<AuditReport, KoloError> {
        self.hit();
        Ok(AuditReport::default())
    }

    async fn audit_integrity(
        &self,
        _organisation_id: Option<LedgerId>,
        _keys: &dyn HashKeyProvider,
    ) -> Result<AuditReport, KoloError> {
        self.hit();
        Ok(AuditReport::default())
    }
}

#[async_trait]
impl PeriodStore for TrackingPorts {
    async fn ensure_period(
        &self,
        _organisation_id: Option<LedgerId>,
        _year: i32,
        _month: i32,
        _actor: &str,
    ) -> Result<(), KoloError> {
        self.hit();
        Ok(())
    }

    async fn ensure_future_periods(
        &self,
        _organisation_id: Option<LedgerId>,
        _months_ahead: u32,
        _actor: &str,
    ) -> Result<Vec<(i32, i32)>, KoloError> {
        self.hit();
        Ok(Vec::new())
    }

    async fn close_period(
        &self,
        _organisation_id: Option<LedgerId>,
        _year: i32,
        _month: i32,
        _actor: &str,
    ) -> Result<bool, KoloError> {
        self.hit();
        Ok(true)
    }

    async fn is_period_locked(
        &self,
        _organisation_id: Option<LedgerId>,
        _year: i32,
        _month: i32,
    ) -> Result<bool, KoloError> {
        self.hit();
        Ok(false)
    }

    async fn set_period_locked(
        &self,
        _organisation_id: Option<LedgerId>,
        _year: i32,
        _month: i32,
        _locked: bool,
        _actor: &str,
    ) -> Result<bool, KoloError> {
        self.hit();
        Ok(true)
    }

    async fn list_books(
        &self,
        _organisation_id: Option<LedgerId>,
    ) -> Result<Vec<BookRow>, KoloError> {
        self.hit();
        Ok(Vec::new())
    }

    async fn create_book(
        &self,
        _organisation_id: Option<LedgerId>,
        code: String,
        name: String,
        currency: String,
        _actor: &str,
    ) -> Result<BookRow, KoloError> {
        self.hit();
        Ok(BookRow {
            id: LedgerId::ZERO,
            organisation_id: None,
            code,
            name,
            currency,
            is_active: true,
        })
    }
}

fn build_ledger(config: LedgerConfig, principal: Principal, ports: Arc<TrackingPorts>) -> Ledger {
    let ctx = ActionContext {
        config: Arc::new(config),
        principal,
        clock: Arc::new(SystemClock),
        ids: Arc::new(MonotonicIdSource::default()),
        authz: Arc::new(StaticAuthz::allow(["__token__"])),
        audit: Arc::new(NoopAuditSink) as Arc<dyn AuditSink>,
        store: ports.clone(),
        reads: Some(ports.clone()),
        journals: Some(ports.clone()),
        audits: Some(ports.clone()),
        periods: Some(ports),
        hash_keys: Arc::new(StaticHashKeyProvider::dev()),
    };
    default_ledger(ctx).expect("default_ledger must build")
}

fn minimal_payload(op: &str) -> Value {
    match op {
        "accounts.create_account" => json!({
            "code": "1000",
            "name": "Cash",
            "account_type": AccountType::Asset,
            "currency": "NGN"
        }),
        "accounts.get_account_balance" => json!({ "accountId": UUID_A }),
        "accounts.get_balance" => json!({ "accountId": UUID_A }),
        "accounts.get_book_balance" => json!({ "accountId": UUID_A, "bookId": UUID_BOOK }),
        "accounts.list_accounts" => json!({}),
        "accounts.update_account" => json!({ "accountId": UUID_A, "name": "Cash Updated" }),
        "audit.verify_chain" => json!({}),
        "audit.verify_integrity" => json!({}),
        "audit.verify_snapshots" => json!({}),
        "books.create" => json!({ "code": "MAIN", "name": "Main Book", "currency": "NGN" }),
        "books.list" => json!({}),
        "books.reconcile" => json!({ "sourceBookId": UUID_A, "targetBookId": UUID_B }),
        "closing.close_period" => json!({ "year": 2025, "month": 1 }),
        "journal.entry_reference" => json!({ "reference": "REF-1" }),
        "journal.next_sequence_number" => json!({}),
        "journal.record_entry" | "journal.validate_entry" => json!({
            "bookId": UUID_BOOK,
            "reference": "REF-1",
            "description": "Sale",
            "lines": [
                { "accountId": UUID_A, "amount": "10.00", "entryType": "Debit", "currency": "NGN" },
                { "accountId": UUID_B, "amount": "10.00", "entryType": "Credit", "currency": "NGN" }
            ]
        }),
        "journal.reverse_entry" => json!({ "entryId": UUID_A, "reason": "correction" }),
        "periods.ensure" => json!({ "year": 2025, "month": 1 }),
        "periods.ensure_future" => json!({ "monthsAhead": 3 }),
        "periods.is_locked" => json!({ "year": 2025, "month": 1 }),
        "periods.lock" => json!({ "year": 2025, "month": 1 }),
        "periods.unlock" => json!({ "year": 2025, "month": 1 }),
        "reporting.export_csv" => json!({ "columns": ["a"], "rows": [["1"]] }),
        "reporting.general_ledger" => json!({ "accountId": UUID_A }),
        "reporting.journal_entry_detail" => json!({ "entryId": UUID_A }),
        "reporting.list_journal_entries" => json!({ "filter": {} }),
        "reporting.trial_balance" => json!({}),
        other => panic!("unexpected operation {other}"),
    }
}

/// Operations granted by the journal/account/book read implication sets
/// (C# `ReadAuthorizationExtensions`). A principal that can act on the ledger
/// keeps the reads that action depends on.
fn is_read_operation(op: &str) -> bool {
    matches!(
        op,
        "accounts.get_account_balance"
            | "accounts.get_balance"
            | "accounts.get_book_balance"
            | "accounts.list_accounts"
            | "audit.verify_chain"
            | "audit.verify_integrity"
            | "audit.verify_snapshots"
            | "books.list"
            | "books.reconcile"
            | "journal.entry_reference"
            | "journal.next_sequence_number"
            | "reporting.export_csv"
            | "reporting.general_ledger"
            | "reporting.journal_entry_detail"
            | "reporting.list_journal_entries"
            | "reporting.trial_balance"
    )
}

fn is_authorized(perm: Option<&str>, op: &str) -> bool {
    match perm {
        Some(REALM_JOURNAL_POST) => {
            matches!(op, "journal.record_entry" | "journal.validate_entry") || is_read_operation(op)
        }
        Some(REALM_JOURNAL_REVERSE) => op == "journal.reverse_entry" || is_read_operation(op),
        Some(REALM_AUDIT_VIEW) => is_read_operation(op),
        Some(REALM_JOURNAL_READ) => matches!(
            op,
            "audit.verify_chain"
                | "audit.verify_integrity"
                | "audit.verify_snapshots"
                | "journal.entry_reference"
                | "journal.next_sequence_number"
                | "reporting.export_csv"
                | "reporting.general_ledger"
                | "reporting.journal_entry_detail"
                | "reporting.list_journal_entries"
                | "reporting.trial_balance"
        ),
        Some(REALM_ACCOUNT_MANAGE) => matches!(
            op,
            "accounts.create_account"
                | "accounts.get_account_balance"
                | "accounts.get_balance"
                | "accounts.get_book_balance"
                | "accounts.list_accounts"
                | "accounts.update_account"
                | "books.create"
                | "books.list"
                | "books.reconcile"
        ),
        Some(REALM_PERIOD_MANAGE) => matches!(
            op,
            "periods.ensure"
                | "periods.ensure_future"
                | "periods.is_locked"
                | "periods.lock"
                | "periods.unlock"
        ),
        Some(REALM_REPORT_READ) => matches!(
            op,
            "accounts.get_account_balance"
                | "accounts.get_balance"
                | "accounts.get_book_balance"
                | "accounts.list_accounts"
                | "audit.verify_chain"
                | "audit.verify_integrity"
                | "audit.verify_snapshots"
                | "books.list"
                | "books.reconcile"
                | "journal.entry_reference"
                | "journal.next_sequence_number"
                | "periods.is_locked"
                | "reporting.export_csv"
                | "reporting.general_ledger"
                | "reporting.journal_entry_detail"
                | "reporting.list_journal_entries"
                | "reporting.trial_balance"
        ),
        // Unknown/unmapped, empty string, or empty permission set -> fail closed.
        Some("finance.admin") | Some("") | None => false,
        Some(other) => panic!("unexpected permission {other}"),
    }
}

#[tokio::test]
async fn t_authz_002_to_010_nine_by_twenty_eight_matrix() {
    let permission_sets: Vec<(Option<&'static str>, Vec<&'static str>)> = vec![
        (Some(REALM_JOURNAL_POST), vec![REALM_JOURNAL_POST]),
        (Some(REALM_JOURNAL_READ), vec![REALM_JOURNAL_READ]),
        (Some(REALM_ACCOUNT_MANAGE), vec![REALM_ACCOUNT_MANAGE]),
        (Some(REALM_PERIOD_MANAGE), vec![REALM_PERIOD_MANAGE]),
        (Some(REALM_REPORT_READ), vec![REALM_REPORT_READ]),
        (Some(REALM_JOURNAL_REVERSE), vec![REALM_JOURNAL_REVERSE]),
        (Some(REALM_AUDIT_VIEW), vec![REALM_AUDIT_VIEW]),
        (Some("finance.admin"), vec!["finance.admin"]),
        (Some(""), vec![""]),
        (None, vec![]),
    ];

    let ports = Arc::new(TrackingPorts::default());
    let base_ledger = build_ledger(
        LedgerConfig::default(),
        Principal::new(LedgerId::ZERO, Some(LedgerId::ZERO)),
        ports.clone(),
    );
    let operations = base_ledger.operations();
    assert_eq!(operations.len(), 28);

    for (label, perms) in permission_sets {
        let principal =
            Principal::new(LedgerId::ZERO, Some(LedgerId::ZERO)).with_permissions(perms);
        let ledger = base_ledger.with_principal(principal);

        for &op in &operations {
            ports.reset();
            let result = ledger.call(op, minimal_payload(op)).await;
            let expected_ok = is_authorized(label, op);

            if expected_ok {
                assert!(
                    !matches!(result, Err(KoloError::PermissionDenied(_))),
                    "perm={label:?} op={op} should be authorized, got {result:?}"
                );
            } else {
                assert!(
                    matches!(result, Err(KoloError::PermissionDenied(_))),
                    "perm={label:?} op={op} should be PermissionDenied, got {result:?}"
                );
                assert_eq!(
                    ports.count(),
                    0,
                    "perm={label:?} op={op} called store before failing authz"
                );
            }
        }
    }

    // `closing.close_period` requires BOTH `finance.period.manage` AND `finance.journal.post`.
    ports.reset();
    let closer = Principal::new(LedgerId::ZERO, Some(LedgerId::ZERO))
        .with_permissions([REALM_PERIOD_MANAGE, REALM_JOURNAL_POST]);
    let close_result = base_ledger
        .with_principal(closer)
        .call(
            "closing.close_period",
            minimal_payload("closing.close_period"),
        )
        .await;
    assert!(
        !matches!(close_result, Err(KoloError::PermissionDenied(_))),
        "closing.close_period with both permissions must not fail authz: {close_result:?}"
    );
}

#[tokio::test]
async fn t_s17_b02_journal_post_principal_can_read() {
    let ports = Arc::new(TrackingPorts::default());
    let principal =
        Principal::new(LedgerId::ZERO, Some(LedgerId::ZERO)).with_permissions([REALM_JOURNAL_POST]);
    let ledger = build_ledger(LedgerConfig::default(), principal, ports);

    for (op, payload) in [
        (
            "reporting.journal_entry_detail",
            json!({ "entryId": UUID_A }),
        ),
        ("journal.entry_reference", json!({ "reference": "REF-1" })),
        ("accounts.list_accounts", json!({})),
        ("books.list", json!({})),
        ("reporting.trial_balance", json!({})),
    ] {
        let result = ledger.call(op, payload).await;
        assert!(
            !matches!(result, Err(KoloError::PermissionDenied(_))),
            "journal.post must imply the read used by {op}: {result:?}"
        );
    }
}

#[tokio::test]
async fn t_s17_b03_audit_view_principal_can_read() {
    let ports = Arc::new(TrackingPorts::default());
    let principal =
        Principal::new(LedgerId::ZERO, Some(LedgerId::ZERO)).with_permissions([REALM_AUDIT_VIEW]);
    let ledger = build_ledger(LedgerConfig::default(), principal, ports);

    for (op, payload) in [
        (
            "reporting.journal_entry_detail",
            json!({ "entryId": UUID_A }),
        ),
        ("accounts.list_accounts", json!({})),
        ("books.list", json!({})),
    ] {
        let result = ledger.call(op, payload).await;
        assert!(
            !matches!(result, Err(KoloError::PermissionDenied(_))),
            "audit.view must imply the read used by {op}: {result:?}"
        );
    }
}

#[tokio::test]
async fn t_authz_030_to_031_forged_organisation_id_is_ignored_principal_enforced() {
    let trusted_org = LedgerId::parse_dotnet_str(UUID_A).expect("valid uuid");
    let forged_org = LedgerId::parse_dotnet_str(UUID_B).expect("valid uuid");
    assert_ne!(trusted_org, forged_org);

    let ports = Arc::new(TrackingPorts::default());
    let principal = Principal::new(LedgerId::ZERO, Some(trusted_org)).with_permissions([
        REALM_REPORT_READ,
        REALM_ACCOUNT_MANAGE,
        REALM_JOURNAL_POST,
    ]);
    let ledger = build_ledger(LedgerConfig::default(), principal, ports.clone());

    // 1. reporting.list_journal_entries overrides filter.organisation_id with Principal.organisation_id.
    ledger
        .call(
            "reporting.list_journal_entries",
            json!({
                "filter": {
                    "organisation_id": UUID_B
                }
            }),
        )
        .await
        .expect("list_journal_entries must succeed");
    {
        let queries = ports.recorded_queries.lock().expect("mutex");
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].filter.organisation_id, Some(trusted_org));
    }

    // 2. accounts.create_account ignores forged organisation_id in body.
    ledger
        .call(
            "accounts.create_account",
            json!({
                "organisation_id": UUID_B,
                "organisationId": UUID_B,
                "code": "1000",
                "name": "Cash",
                "account_type": AccountType::Asset,
                "currency": "NGN"
            }),
        )
        .await
        .expect("create_account must succeed");
    {
        let accounts = ports.recorded_accounts.lock().expect("mutex");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].organisation_id, Some(trusted_org));
    }

    // 3. journal.record_entry ignores forged organisation_id in body.
    ledger
        .call(
            "journal.record_entry",
            json!({
                "organisation_id": UUID_B,
                "organisationId": UUID_B,
                "bookId": UUID_BOOK,
                "reference": "REF-TENANT",
                "description": "Tenant test",
                "lines": [
                    { "accountId": UUID_A, "amount": "10.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": UUID_B, "amount": "10.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        )
        .await
        .expect("record_entry must succeed");
    let entries = ports.recorded_entries.lock().expect("mutex");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].organisation_id, Some(trusted_org));
}

#[tokio::test]
async fn t_authz_040_to_042_require_distinct_approver_enforces_segregation_of_duties() {
    let actor_id = LedgerId::parse_dotnet_str(UUID_A).expect("valid uuid");
    let approver_id = UUID_B;

    let config = LedgerConfig {
        require_distinct_approver: true,
        approver_permission: "finance.journal.approve".to_owned(),
        ..LedgerConfig::default()
    };
    let approver_perm = config.approver_permission.clone();

    let ports = Arc::new(TrackingPorts::default());

    let entry_body = |approved_by: &str| {
        json!({
            "bookId": UUID_BOOK,
            "reference": "REF-SOD-1",
            "description": "Segregation of duties test",
            "approvedByUserId": approved_by,
            "lines": [
                { "accountId": UUID_A, "amount": "25.00", "entryType": "Debit", "currency": "NGN" },
                { "accountId": UUID_B, "amount": "25.00", "entryType": "Credit", "currency": "NGN" }
            ]
        })
    };

    // T-AUTHZ-040: actor == approver -> Validation error.
    let self_approver = Principal::new(actor_id, Some(LedgerId::ZERO))
        .with_permissions([REALM_JOURNAL_POST, approver_perm.as_str()]);
    let ledger = build_ledger(config.clone(), self_approver, ports.clone());
    let err = ledger
        .call("journal.record_entry", entry_body(UUID_A))
        .await
        .expect_err("self-approval must be rejected");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation for self-approval, got {err:?}"
    );
    assert_eq!(ports.count(), 0);

    // T-AUTHZ-041: distinct approver without approver_permission -> PermissionDenied.
    let missing_approver_perm =
        Principal::new(actor_id, Some(LedgerId::ZERO)).with_permissions([REALM_JOURNAL_POST]);
    let ledger = build_ledger(config.clone(), missing_approver_perm, ports.clone());
    let err = ledger
        .call("journal.record_entry", entry_body(approver_id))
        .await
        .expect_err("missing approver permission must be rejected");
    assert!(
        matches!(err, KoloError::PermissionDenied(_)),
        "expected PermissionDenied when lacking approver_permission, got {err:?}"
    );
    assert_eq!(ports.count(), 0);

    // T-AUTHZ-042: distinct approver with approver_permission -> accepted.
    let valid_approver = Principal::new(actor_id, Some(LedgerId::ZERO))
        .with_permissions([REALM_JOURNAL_POST, approver_perm.as_str()]);
    let ledger = build_ledger(config, valid_approver, ports.clone());
    let res = ledger
        .call("journal.record_entry", entry_body(approver_id))
        .await;
    assert!(
        res.is_ok(),
        "distinct approver with approver_permission must be accepted, got {res:?}"
    );
    assert_eq!(ports.count(), 1);
}

#[tokio::test]
async fn t_authz_043_distinct_approver_policy_can_be_disabled() {
    // T-AUTHZ-043: with require_distinct_approver=false the actor may also be
    // the approver; the write is accepted and recorded once.
    let actor_id = LedgerId::parse_dotnet_str(UUID_A).expect("valid uuid");
    let config = LedgerConfig {
        require_distinct_approver: false,
        ..LedgerConfig::default()
    };
    let ports = Arc::new(TrackingPorts::default());
    let principal =
        Principal::new(actor_id, Some(LedgerId::ZERO)).with_permissions([REALM_JOURNAL_POST]);
    let ledger = build_ledger(config, principal, ports.clone());

    let res = ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": UUID_BOOK,
                "reference": "REF-SOD-OFF",
                "description": "Self-approval allowed when the policy is off",
                "approvedByUserId": UUID_A,
                "lines": [
                    { "accountId": UUID_A, "amount": "25.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": UUID_B, "amount": "25.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        )
        .await;
    assert!(
        res.is_ok(),
        "self-approval must be accepted when require_distinct_approver is false, got {res:?}"
    );
    assert_eq!(ports.count(), 1);
}

#[tokio::test]
async fn t_authz_044_custom_approver_permission_is_the_only_accepted_one() {
    // T-AUTHZ-044: the configured approver_permission, not the default
    // `finance.journal.approve`, decides who may approve.
    let actor_id = LedgerId::parse_dotnet_str(UUID_A).expect("valid uuid");
    let approver_id = UUID_B;
    let config = LedgerConfig {
        require_distinct_approver: true,
        approver_permission: "ledger.custom.approve".to_owned(),
        ..LedgerConfig::default()
    };
    let entry_body = || {
        json!({
            "bookId": UUID_BOOK,
            "reference": "REF-SOD-CUSTOM",
            "description": "Custom approver permission",
            "approvedByUserId": approver_id,
            "lines": [
                { "accountId": UUID_A, "amount": "25.00", "entryType": "Debit", "currency": "NGN" },
                { "accountId": UUID_B, "amount": "25.00", "entryType": "Credit", "currency": "NGN" }
            ]
        })
    };

    let ports = Arc::new(TrackingPorts::default());
    let default_only = Principal::new(actor_id, Some(LedgerId::ZERO))
        .with_permissions([REALM_JOURNAL_POST, "finance.journal.approve"]);
    let ledger = build_ledger(config.clone(), default_only, ports.clone());
    let err = ledger
        .call("journal.record_entry", entry_body())
        .await
        .expect_err("the default permission must not satisfy a custom approver policy");
    assert!(
        matches!(err, KoloError::PermissionDenied(_)),
        "expected PermissionDenied for the wrong approver permission, got {err:?}"
    );
    assert_eq!(ports.count(), 0);

    let configured = Principal::new(actor_id, Some(LedgerId::ZERO))
        .with_permissions([REALM_JOURNAL_POST, "ledger.custom.approve"]);
    let ledger = build_ledger(config, configured, ports.clone());
    ledger
        .call("journal.record_entry", entry_body())
        .await
        .expect("the configured approver permission must be accepted");
    assert_eq!(ports.count(), 1);
}
