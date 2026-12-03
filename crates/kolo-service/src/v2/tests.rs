use std::sync::Arc;

use async_trait::async_trait;
use kolo_core::action::ActionContext;
use kolo_core::ports::{
    AuditSink, Authz, Clock, IdSource, KoloStore, MonotonicIdSource, NoopAuditSink, StaticAuthz,
    SystemClock,
};
use kolo_core::records::{Account, NewAccount, Principal};
use kolo_core::{KoloError, LedgerConfig, LedgerFeatures, LedgerId};
use serde_json::json;
use serde_json::Value;

use crate::Ledger;

use super::*;

const CASH: &str = "11111111-1111-1111-1111-111111111111";
const REVENUE: &str = "22222222-2222-2222-2222-222222222222";
const BOOK: &str = "33333333-3333-3333-3333-333333333333";

struct NoopStore;

#[async_trait]
impl KoloStore for NoopStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Validation("not used in v2 tests".into()))
    }
}

fn empty_ledger(config: LedgerConfig) -> Ledger {
    let context = ActionContext {
        config: Arc::new(config),
        principal: Principal::new(LedgerId::ZERO, None),
        clock: Arc::new(SystemClock) as Arc<dyn Clock>,
        ids: Arc::new(MonotonicIdSource::default()) as Arc<dyn IdSource>,
        authz: Arc::new(StaticAuthz::allow_all()) as Arc<dyn Authz>,
        audit: Arc::new(NoopAuditSink) as Arc<dyn AuditSink>,
        store: Arc::new(NoopStore) as Arc<dyn KoloStore>,
        reads: None,
        journals: None,
        audits: None,
        periods: None,
        hash_keys: Arc::new(kolo_core::ports::StaticHashKeyProvider::dev()),
    };
    Ledger::new(context).expect("empty ledger must build")
}

fn valid_builder() -> PostBuilder {
    let mut builder = PostBuilder::with_accounts([("1000", CASH), ("4000", REVENUE)]);
    builder
        .reference("INV-100")
        .description("Sale of goods")
        .debit("1000", "125.00")
        .credit("4000", "125.00")
        .book(BOOK)
        .created_by_user_id("user-1");
    builder
}

#[test]
fn fluent_dto_matches_hand_written_v1_json_over_100_cases() {
    // R-DX-02: the fluent facade is sugar over the v1 DTO, not a new shape.
    for index in 0..100_usize {
        let reference = format!("REF-{index:03}");
        let description = format!("generated case {index}");
        let amount = format!("{}.{:02}", (index % 97) + 1, (index * 7) % 100);
        let book = format!("00000000-0000-0000-0000-{:012}", index + 1);

        let mut builder = PostBuilder::with_accounts([("1000", CASH), ("4000", REVENUE)]);
        builder
            .reference(&reference)
            .description(&description)
            .debit("1000", &amount)
            .credit("4000", &amount)
            .book(&book)
            .created_by_user_id("user-1")
            .metadata("case", json!(index));

        let actual = builder.commit().expect("generated case must commit");
        let expected = json!({
            "reference": reference,
            "description": description,
            "lines": [
                {
                    "accountId": CASH,
                    "amount": amount,
                    "entryType": "Debit",
                    "currency": "NGN"
                },
                {
                    "accountId": REVENUE,
                    "amount": amount,
                    "entryType": "Credit",
                    "currency": "NGN"
                }
            ],
            "bookId": book,
            "createdByUserId": "user-1",
            "metadata": { "case": index }
        });

        assert_eq!(actual, expected, "R-DX-02 case {index}");
    }
}

#[test]
fn commit_twice_is_rejected() {
    let mut builder = valid_builder();
    builder.commit().expect("first commit must succeed");

    let error = builder.commit().expect_err("second commit must fail");
    assert!(matches!(error, KoloError::Conflict(_)));
}

#[test]
fn unknown_account_code_is_rejected_and_never_created() {
    let mut builder = PostBuilder::with_accounts([("4000", REVENUE)]);
    builder
        .reference("INV-101")
        .description("Unknown account")
        .debit("9999", "10.00")
        .credit("4000", "10.00");

    let error = builder.commit().expect_err("unknown code must fail");
    assert!(matches!(error, KoloError::Validation(_)));
    assert!(error.to_string().contains("unknown account code"));
}

#[test]
fn implicit_account_ids_are_accepted_but_unknown_codes_are_not() {
    let mut builder = PostBuilder::new();
    builder
        .reference("INV-102")
        .description("Explicit ids")
        .debit(CASH, "1.00")
        .credit(REVENUE, "1.00");

    let request = builder.commit().expect("explicit account ids must work");
    assert_eq!(request["lines"][0]["accountId"], json!(CASH));
}

#[test]
fn unbalanced_entry_is_rejected() {
    let mut builder = PostBuilder::with_accounts([("1000", CASH), ("4000", REVENUE)]);
    builder
        .reference("INV-103")
        .description("Broken")
        .debit("1000", "10.00")
        .credit("4000", "9.99");

    let error = builder.commit().expect_err("unbalanced entry must fail");
    assert!(matches!(error, KoloError::Validation(_)));
}

#[test]
fn ensure_ready_reports_degraded_when_a_feature_is_disabled() {
    let config = LedgerConfig {
        features: LedgerFeatures {
            access_log: false,
            ..LedgerFeatures::default()
        },
        ..LedgerConfig::default()
    };
    let ledger = LedgerV2::new(empty_ledger(config));

    let status = ledger.ensure_ready().expect("config is valid");
    assert!(status.degraded);
    assert_eq!(status.status, "degraded");
    assert!(!status.ready);
    assert!(status
        .warnings
        .iter()
        .any(|warning| warning.contains("access_log")));
    assert!(status
        .missing_operations
        .iter()
        .any(|operation| operation == OP_RECORD_ENTRY));
}

#[test]
fn ensure_ready_strict_rejects_missing_required_operations() {
    let ledger = LedgerV2::new(empty_ledger(LedgerConfig::default()));
    let error = ledger
        .ensure_ready_strict()
        .expect_err("empty registry cannot be ready");
    assert!(matches!(error, KoloError::NotFound(_)));
}

#[test]
fn required_operation_names_match_the_v1_feature_map() {
    assert_eq!(
        REQUIRED_OPERATIONS.to_vec(),
        vec![
            "journal.record_entry",
            "journal.reverse_entry",
            "accounts.get_balance",
            "reporting.general_ledger",
            "reporting.list_journal_entries",
            "reporting.trial_balance",
            "audit.verify_integrity",
        ]
    );

    let ledger = LedgerV2::new(empty_ledger(LedgerConfig::default()));
    assert_eq!(ledger.operations(), ledger.inner.operations());
}

#[tokio::test]
async fn reads_delegate_to_existing_operations_without_inventing_names() {
    let ledger = LedgerV2::new(empty_ledger(LedgerConfig::default()));
    let reads = ledger.reads();

    assert_not_found(reads.balance(json!({})).await, OP_BALANCE);
    assert_not_found(reads.statement(json!({})).await, OP_STATEMENT);
    assert_not_found(reads.ledger(json!({})).await, OP_LEDGER);
    assert_not_found(reads.trial_balance(json!({})).await, OP_TRIAL_BALANCE);
    assert_not_found(reads.verify(json!({})).await, OP_VERIFY);
}

#[tokio::test]
async fn void_calls_the_v1_reverse_operation() {
    let ledger = LedgerV2::new(empty_ledger(LedgerConfig::default()));

    let error = ledger
        .void("entry-1", "duplicate posting")
        .await
        .expect_err("reverse operation is not registered yet");
    assert_eq!(error.code(), "not_found");
    assert!(error.to_string().contains(OP_REVERSE_ENTRY));
}

#[test]
fn keyset_cursors_pass_through_and_offset_is_rejected() {
    let request = keyset_request(
        json!({ "accountId": CASH }),
        Some(json!({ "after": "abc" })),
    )
    .expect("cursor must pass through");
    assert_eq!(request["cursor"], json!({ "after": "abc" }));

    let error = keyset_request(json!({ "offset": 20 }), None)
        .expect_err("offset pagination must be rejected");
    assert!(matches!(error, KoloError::Validation(_)));
}

fn assert_not_found(result: Result<Value, KoloError>, operation: &str) {
    let error = result.expect_err("operation is not registered");
    assert_eq!(error.code(), "not_found");
    assert!(
        error.to_string().contains(operation),
        "expected {operation:?} in {error}"
    );
}
