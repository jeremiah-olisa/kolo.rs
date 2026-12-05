//! Error catalogue, redaction, and operation registry tests.
//!
//! Covers:
//! - T-OPS-001: Exact count (28) and names of registered operations in `default_ledger`.
//! - T-ERR-001..007: Every `KoloError` variant maps to its stable `.code()`.
//! - T-ERR-008..009: Malformed JSON / UUID / decimal / date inputs return `Validation` or `Serialization`, never panic.
//! - T-ERR-010: Unknown operation returns `NotFound`.
//! - T-ERR-020..021: `KoloError::redact` hides embedded identifiers while preserving `.code()`.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use kolo_core::ports::{
    KoloStore, MonotonicIdSource, NoopAuditSink, StaticAuthz, StaticHashKeyProvider, SystemClock,
};
use kolo_core::records::{Account, NewAccount, Principal};
use kolo_core::{ActionContext, KoloError, LedgerConfig, LedgerId};
use kolo_service::{default_ledger, Ledger};
use serde_json::json;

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

#[test]
fn t_ops_001_all_28_operations_are_registered() {
    let ledger = test_ledger();
    let ops = ledger.operations();
    assert_eq!(ops.len(), 28, "expected exactly 28 operations, got {ops:?}");

    let expected: BTreeSet<&'static str> = [
        "accounts.create_account",
        "accounts.get_account_balance",
        "accounts.get_balance",
        "accounts.get_book_balance",
        "accounts.list_accounts",
        "accounts.update_account",
        "audit.verify_chain",
        "audit.verify_integrity",
        "audit.verify_snapshots",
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
    ]
    .into_iter()
    .collect();

    let actual: BTreeSet<&'static str> = ops.into_iter().collect();
    assert_eq!(actual, expected);
}

#[test]
fn t_err_001_to_007_every_kolo_error_variant_maps_to_exact_code() {
    let serde_err = serde_json::from_str::<serde_json::Value>("not-json").unwrap_err();

    let cases: Vec<(KoloError, &'static str)> = vec![
        (
            KoloError::Validation("bad input".into()),
            "validation_failed",
        ),
        (
            KoloError::PermissionDenied("no perm".into()),
            "permission_denied",
        ),
        (KoloError::Config("bad cfg".into()), "configuration_invalid"),
        (KoloError::NotFound("missing".into()), "not_found"),
        (KoloError::Conflict("dup".into()), "conflict"),
        (KoloError::PeriodLocked("2025-01".into()), "period_locked"),
        (KoloError::Timeout("slow".into()), "timeout"),
        (KoloError::Integrity("tamper".into()), "integrity_violation"),
        (KoloError::Store("db down".into()), "store_error"),
        (KoloError::Serialization(serde_err), "serialization_error"),
    ];

    for (err, expected_code) in cases {
        assert_eq!(err.code(), expected_code);
    }
}

#[test]
fn t_err_020_to_021_redact_hides_embedded_identifiers_and_preserves_code() {
    let secret = "acct-secret-id-998877";
    let generic = "operation failed";

    let redactable = vec![
        KoloError::Validation(format!("invalid {secret}")),
        KoloError::PermissionDenied(format!("denied for {secret}")),
        KoloError::NotFound(format!("missing {secret}")),
        KoloError::Conflict(format!("duplicate {secret}")),
        KoloError::PeriodLocked(format!("locked {secret}")),
    ];

    for err in redactable {
        let code = err.code();
        let redacted = err.redact(generic);
        assert_eq!(redacted.code(), code, "redact must preserve code");
        let msg = redacted.to_string();
        assert!(
            !msg.contains(secret),
            "redacted message {msg:?} leaked identifier {secret:?}"
        );
        assert!(
            msg.contains(generic),
            "redacted message {msg:?} did not contain generic text {generic:?}"
        );
    }

    // Non-redactable variants preserve their code when passed through redact().
    let serde_err = serde_json::from_str::<serde_json::Value>("not-json").unwrap_err();
    let passthrough = vec![
        KoloError::Config(format!("cfg {secret}")),
        KoloError::Integrity(format!("hash {secret}")),
        KoloError::Store(format!("sql {secret}")),
        KoloError::Timeout(format!("timeout {secret}")),
        KoloError::Serialization(serde_err),
    ];

    for err in passthrough {
        let code = err.code();
        let redacted = err.redact(generic);
        assert_eq!(redacted.code(), code, "redact must preserve code");
    }
}

#[tokio::test]
async fn t_err_008_to_009_malformed_inputs_return_validation_or_serialization_never_panic() {
    let ledger = test_ledger();

    let malformed_cases = vec![
        // Malformed JSON shapes
        ("accounts.create_account", json!(null)),
        ("accounts.create_account", json!("not-an-object")),
        (
            "accounts.create_account",
            json!({ "code": 123, "name": true }),
        ),
        ("journal.record_entry", json!({})),
        (
            "reporting.list_journal_entries",
            json!({ "page_size": "ten" }),
        ),
        // Malformed UUIDs
        (
            "accounts.get_balance",
            json!({ "accountId": "not-a-valid-uuid" }),
        ),
        (
            "journal.record_entry",
            json!({
                "bookId": "not-a-uuid",
                "reference": "REF-1",
                "description": "test",
                "lines": [
                    { "accountId": "11111111-1111-1111-1111-111111111111", "amount": "10.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": "22222222-2222-2222-2222-222222222222", "amount": "10.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        ),
        // Malformed decimal amounts
        (
            "journal.record_entry",
            json!({
                "bookId": "33333333-3333-3333-3333-333333333333",
                "reference": "REF-2",
                "description": "test",
                "lines": [
                    { "accountId": "11111111-1111-1111-1111-111111111111", "amount": "not-a-decimal", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": "22222222-2222-2222-2222-222222222222", "amount": "10.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        ),
        (
            "accounts.create_account",
            json!({
                "code": "1000",
                "name": "Cash",
                "accountType": "Asset",
                "minimumBalance": "NaN"
            }),
        ),
        // Malformed dates
        (
            "journal.record_entry",
            json!({
                "bookId": "33333333-3333-3333-3333-333333333333",
                "reference": "REF-3",
                "description": "test",
                "entryDate": "not-a-date",
                "lines": [
                    { "accountId": "11111111-1111-1111-1111-111111111111", "amount": "10.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": "22222222-2222-2222-2222-222222222222", "amount": "10.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        ),
        (
            "reporting.list_journal_entries",
            json!({
                "filter": { "date_from": "2025-99-99T00:00:00Z" }
            }),
        ),
    ];

    for (op, body) in malformed_cases {
        let err = ledger
            .call(op, body.clone())
            .await
            .expect_err(&format!("expected error for {op} with {body}"));
        assert!(
            matches!(err, KoloError::Validation(_) | KoloError::Serialization(_)),
            "expected Validation or Serialization for {op} with {body}, got {err:?}"
        );
    }
}

#[tokio::test]
async fn t_err_010_unknown_operation_returns_not_found() {
    let ledger = test_ledger();
    let err = ledger
        .call("nonexistent.operation", json!({}))
        .await
        .expect_err("unknown operation must fail");
    assert!(matches!(err, KoloError::NotFound(_)));
    assert_eq!(err.code(), "not_found");
}
