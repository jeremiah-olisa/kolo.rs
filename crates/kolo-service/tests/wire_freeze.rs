//! Wire-format and operation-registry freeze tests (`T-WIRE-001`).

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use kolo_core::audit::AuditReport;
use kolo_core::ports::{
    KoloStore, MonotonicIdSource, NoopAuditSink, StaticAuthz, StaticHashKeyProvider, SystemClock,
};
use kolo_core::reads::{AccountRow, BookRow, TrialBalanceRow};
use kolo_core::records::{
    Account, AccountType, JournalEntryV3, JournalLineV3, NewAccount, Principal,
};
use kolo_core::{ActionContext, KoloError, LedgerConfig, LedgerId, Money, Timestamp};
use kolo_service::modules::closing::features::close_period::ClosePeriodResponse;
use kolo_service::{default_ledger, Ledger};
use serde::Serialize;

struct NoopStore;

#[async_trait]
impl KoloStore for NoopStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Store("noop".to_owned()))
    }
}

fn test_ledger() -> Ledger {
    let ctx = ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal: Principal::new(LedgerId::ZERO, Some(LedgerId::ZERO)),
        clock: Arc::new(SystemClock),
        ids: Arc::new(MonotonicIdSource::default()),
        authz: Arc::new(StaticAuthz::allow_all()),
        audit: Arc::new(NoopAuditSink),
        store: Arc::new(NoopStore),
        reads: None,
        journals: None,
        audits: None,
        periods: None,
        hash_keys: Arc::new(StaticHashKeyProvider::dev()),
    };
    default_ledger(ctx).expect("default_ledger must build")
}

fn json_keys<T: Serialize>(value: &T) -> BTreeSet<String> {
    let v = serde_json::to_value(value).expect("serialize wire struct");
    v.as_object()
        .expect("wire struct must serialize as JSON object")
        .keys()
        .cloned()
        .collect()
}

fn expected_keys(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|k| (*k).to_owned()).collect()
}

/// The 27-operation baseline frozen before Week 3.
const FROZEN_BASELINE_27: [&str; 27] = [
    "accounts.create_account",
    "accounts.get_account_balance",
    "accounts.get_balance",
    "accounts.get_book_balance",
    "accounts.list_accounts",
    "accounts.update_account",
    "audit.verify_chain",
    "audit.verify_integrity",
    "books.create",
    "books.list",
    "books.reconcile",
    "closing.close_period",
    "journal.entry_reference",
    "journal.next_sequence_number",
    "journal.record_entry",
    "journal.reverse_entry",
    "journal.validate_entry",
    "periods.ensure",
    "periods.ensure_future",
    "periods.is_locked",
    "periods.lock",
    "periods.unlock",
    "reporting.export_csv",
    "reporting.general_ledger",
    "reporting.journal_entry_detail",
    "reporting.list_journal_entries",
    "reporting.trial_balance",
];

/// Operations added after the 27-operation baseline. Additive entries are
/// explicit: a silent operation is a wire-contract change, not a refactor.
const ADDITIVE_OPERATIONS: &[&str] = &["audit.verify_snapshots"];

#[test]
fn t_wire_001_operation_names_are_frozen() {
    let ledger = test_ledger();
    let ops = ledger.operations();
    let mut expected: Vec<&str> = FROZEN_BASELINE_27
        .iter()
        .chain(ADDITIVE_OPERATIONS.iter())
        .copied()
        .collect();
    expected.sort_unstable();
    assert_eq!(ops.len(), 28);
    assert_eq!(ops, expected);
}

#[test]
fn t_wire_003_operation_additions_are_an_explicit_additive_record() {
    let ledger = test_ledger();
    let ops = ledger.operations();
    let added: Vec<&str> = ops
        .iter()
        .copied()
        .filter(|operation| !FROZEN_BASELINE_27.contains(operation))
        .collect();
    assert_eq!(
        added, ADDITIVE_OPERATIONS,
        "every post-baseline operation must be listed as an additive record"
    );
    assert_eq!(ops.len(), 27 + ADDITIVE_OPERATIONS.len());
}

#[test]
fn t_wire_001_dto_json_fields_are_frozen() {
    let ts = Timestamp::parse_dotnet_o("2026-01-01T00:00:00.0000000Z").expect("valid ts");
    let zero_money: Money = "0.00".parse().expect("valid money");

    let line = JournalLineV3 {
        id: LedgerId::ZERO,
        account_id: LedgerId::ZERO,
        amount: zero_money,
        is_debit: true,
        currency: "NGN".to_owned(),
        balance_before: zero_money,
        balance_after: zero_money,
        description: None,
        created_by_user_id: None,
        metadata_json: None,
        account_type: Some(AccountType::Asset),
    };
    assert_eq!(
        json_keys(&line),
        expected_keys(&[
            "account_id",
            "account_type",
            "amount",
            "balance_after",
            "balance_before",
            "created_by_user_id",
            "currency",
            "description",
            "id",
            "is_debit",
            "metadata_json",
        ])
    );

    let entry = JournalEntryV3 {
        id: Some(LedgerId::ZERO),
        hash: Some("0".repeat(64)),
        sequence_number: 1,
        reference: "REF-1".to_owned(),
        description: "desc".to_owned(),
        previous_hash: "0".repeat(64),
        source: "api".to_owned(),
        is_reversal: false,
        signature_version: "HMAC-SHA256".to_owned(),
        organisation_id: Some(LedgerId::ZERO),
        book_id: LedgerId::ZERO,
        key_id: None,
        created_by_user_id: "user".to_owned(),
        created_by_user_name: None,
        approved_by_user_id: None,
        approved_at: None,
        reversed_entry_id: None,
        reversal_reason: None,
        correlation_id: None,
        request_ip: None,
        user_agent: None,
        entry_date: ts,
        created_at: ts,
        lines: vec![line],
        metadata: None,
    };
    assert_eq!(
        json_keys(&entry),
        expected_keys(&[
            "approved_at",
            "approved_by_user_id",
            "book_id",
            "correlation_id",
            "created_at",
            "created_by_user_id",
            "created_by_user_name",
            "description",
            "entry_date",
            "hash",
            "id",
            "is_reversal",
            "key_id",
            "lines",
            "metadata",
            "organisation_id",
            "previous_hash",
            "reference",
            "request_ip",
            "reversal_reason",
            "reversed_entry_id",
            "sequence_number",
            "signature_version",
            "source",
            "user_agent",
        ])
    );

    let tb_row = TrialBalanceRow {
        account_id: LedgerId::ZERO,
        code: "1000".to_owned(),
        name: "Cash".to_owned(),
        account_type: AccountType::Asset,
        debit: zero_money,
        credit: zero_money,
        balance: zero_money,
    };
    assert_eq!(
        json_keys(&tb_row),
        expected_keys(&[
            "account_id",
            "account_type",
            "balance",
            "code",
            "credit",
            "debit",
            "name",
        ])
    );

    let account_row = AccountRow {
        id: LedgerId::ZERO,
        organisation_id: Some(LedgerId::ZERO),
        code: "1000".to_owned(),
        name: "Cash".to_owned(),
        account_type: AccountType::Asset,
        currency: "NGN".to_owned(),
        is_system: false,
        parent_account_id: None,
        path: Some("/1000/".to_owned()),
        metadata_json: None,
        allow_negative_balance: false,
        allow_contra_normal_posting: false,
        minimum_balance: None,
        maximum_balance: Some(zero_money),
        minimum_transaction_amount: Some(zero_money),
        maximum_transaction_amount: Some(zero_money),
        allowed_posting_sides: kolo_core::records::AccountPostingSides::DebitOnly,
        created_at: ts,
        updated_at: ts,
    };
    assert_eq!(
        json_keys(&account_row),
        expected_keys(&[
            "account_type",
            "allow_contra_normal_posting",
            "allow_negative_balance",
            "allowed_posting_sides",
            "code",
            "created_at",
            "currency",
            "id",
            "is_system",
            "maximum_balance",
            "maximum_transaction_amount",
            "metadata_json",
            "minimum_balance",
            "minimum_transaction_amount",
            "name",
            "organisation_id",
            "parent_account_id",
            "path",
            "updated_at",
        ])
    );
    // Additive fields keep the existing wire types: money is a decimal string.
    let account_json = serde_json::to_value(&account_row).expect("serialize account row");
    assert_eq!(account_json["maximum_balance"], "0.00");
    assert_eq!(account_json["minimum_transaction_amount"], "0.00");
    assert_eq!(account_json["maximum_transaction_amount"], "0.00");
    assert_eq!(account_json["allowed_posting_sides"], "DebitOnly");

    let book_row = BookRow {
        id: LedgerId::ZERO,
        organisation_id: Some(LedgerId::ZERO),
        name: "Main".to_owned(),
        code: "MAIN".to_owned(),
        currency: "NGN".to_owned(),
        is_active: true,
    };
    assert_eq!(
        json_keys(&book_row),
        expected_keys(&[
            "code",
            "currency",
            "id",
            "is_active",
            "name",
            "organisation_id",
        ])
    );

    let close_resp = ClosePeriodResponse {
        year: 2026,
        month: 1,
        locked: true,
        entries: vec![entry],
    };
    assert_eq!(
        json_keys(&close_resp),
        expected_keys(&["entries", "locked", "month", "year"])
    );

    let audit_report = AuditReport::default();
    assert_eq!(
        json_keys(&audit_report),
        expected_keys(&["entries_checked", "failures", "lines_checked"])
    );
}
