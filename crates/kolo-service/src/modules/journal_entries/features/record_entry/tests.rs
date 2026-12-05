use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::{
    AuditSink, Clock, HashKeyProvider, IdSource, JournalStore, KoloStore, NewJournalEntry,
    NewJournalLine, NoopAuditSink, StaticAuthz, StaticHashKeyProvider,
};
use kolo_core::records::{
    Account, JournalEntryV3, JournalLineV3, NewAccount, Principal, REALM_JOURNAL_POST,
};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Money, Timestamp};

use super::command::{RecordEntryCommand, RecordEntryLine};

const BOOK: &str = "11111111-1111-1111-1111-111111111111";
const CASH: &str = "22222222-2222-2222-2222-222222222222";
const PAYABLE: &str = "33333333-3333-3333-3333-333333333333";

struct NoopStore;

#[async_trait]
impl KoloStore for NoopStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Store("not used".into()))
    }
}

#[derive(Default)]
struct MockJournals {
    seen: Mutex<Option<NewJournalEntry>>,
    key: Mutex<usize>,
}

#[async_trait]
impl JournalStore for MockJournals {
    async fn record_entry(
        &self,
        request: NewJournalEntry,
        key: &[u8],
    ) -> Result<JournalEntryV3, KoloError> {
        *self.seen.lock().unwrap() = Some(request.clone());
        *self.key.lock().unwrap() = key.len();
        let lines = request
            .lines
            .iter()
            .map(|line| JournalLineV3 {
                id: LedgerId::ZERO,
                account_id: line.account_id,
                amount: line.amount,
                is_debit: line.is_debit,
                currency: line.currency.clone(),
                balance_before: Money::from_units(0, 8),
                balance_after: Money::from_units(10_00000000, 8),
                description: line.description.clone(),
                created_by_user_id: Some(request.created_by_user_id.clone()),
                metadata_json: None,
                account_type: None,
            })
            .collect();
        Ok(JournalEntryV3 {
            id: Some(LedgerId::ZERO),
            hash: Some("test-hash".to_owned()),
            sequence_number: 7,
            reference: request.reference,
            description: request.description,
            previous_hash: "GENESIS".into(),
            source: request.source,
            is_reversal: request.is_reversal,
            signature_version: kolo_core::hash::SIGNATURE_VERSION.into(),
            organisation_id: request.organisation_id,
            book_id: request.book_id,
            key_id: request.key_id,
            created_by_user_id: request.created_by_user_id,
            created_by_user_name: request.created_by_user_name,
            approved_by_user_id: request.approved_by_user_id,
            approved_at: request.approved_at,
            reversed_entry_id: None,
            reversal_reason: None,
            correlation_id: request.correlation_id,
            request_ip: request.request_ip,
            user_agent: request.user_agent,
            entry_date: request.entry_date,
            created_at: request.created_at,
            lines,
            metadata: request.metadata,
        })
    }
}

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_nanos(1_704_067_200_123_456_700)
    }
}

struct FixedIds;
impl IdSource for FixedIds {
    fn new_id(&self) -> LedgerId {
        LedgerId::ZERO
    }
}

fn context(
    granted: &[&str],
    journals: Option<Arc<dyn JournalStore>>,
    hash_keys: Arc<dyn HashKeyProvider>,
) -> ActionContext {
    ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal: Principal::new(
            LedgerId::parse_dotnet_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").unwrap(),
            Some(LedgerId::parse_dotnet_str("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb").unwrap()),
        )
        .with_permissions(granted.iter().copied()),
        clock: Arc::new(FixedClock),
        ids: Arc::new(FixedIds),
        authz: Arc::new(StaticAuthz::allow(granted.iter().copied())),
        audit: Arc::new(NoopAuditSink) as Arc<dyn AuditSink>,
        store: Arc::new(NoopStore) as Arc<dyn KoloStore>,
        reads: None,
        journals,
        audits: None,
        periods: None,
        hash_keys,
    }
}

fn line(account: &str, amount: &str, entry_type: &str) -> RecordEntryLine {
    RecordEntryLine {
        account_id: account.to_owned(),
        amount: amount.to_owned(),
        entry_type: entry_type.to_owned(),
        currency: "NGN".to_owned(),
        description: None,
    }
}

fn command() -> RecordEntryCommand {
    RecordEntryCommand {
        book_id: BOOK.to_owned(),
        reference: "INV-001".to_owned(),
        description: "balanced posting".to_owned(),
        lines: vec![
            line(CASH, "10.00", "Debit"),
            line(PAYABLE, "10.00", "Credit"),
        ],
        entry_date: Some("2026-01-01T00:00:00.0000000Z".to_owned()),
        source: Some("API".to_owned()),
        created_by_user_id: Some("spoofed".to_owned()),
        created_by_user_name: Some("Poster".to_owned()),
        correlation_id: None,
        request_ip: None,
        user_agent: None,
        metadata: None,
        approved_by_user_id: None,
        approved_at: None,
        key_id: None,
        check_balance: None,
    }
}

fn ctx_with(journals: Arc<MockJournals>) -> ActionContext {
    context(
        &[REALM_JOURNAL_POST],
        Some(journals),
        Arc::new(StaticHashKeyProvider::dev()),
    )
}

#[tokio::test]
async fn balanced_entry_reaches_the_journal_store_with_trusted_actor_and_tenant() {
    let journals = Arc::new(MockJournals::default());
    let entry = command()
        .execute(&ctx_with(journals.clone()))
        .await
        .unwrap();

    assert_eq!(entry.sequence_number, 7);
    let seen = journals.seen.lock().unwrap();
    let request = seen.as_ref().unwrap();
    assert_eq!(
        request.organisation_id.unwrap().to_string(),
        "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"
    );
    assert_eq!(
        request.created_by_user_id,
        "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"
    );
    assert_eq!(request.lines.len(), 2);
    assert!(*journals.key.lock().unwrap() >= 32);
    assert_eq!(
        request.created_at.format_dotnet_o(),
        "2024-01-01T00:00:00.1234567Z"
    );
}

#[tokio::test]
async fn unbalanced_entry_is_rejected_before_the_store() {
    let journals = Arc::new(MockJournals::default());
    let mut cmd = command();
    cmd.lines[1].amount = "9.99".to_owned();
    let error = cmd.execute(&ctx_with(journals.clone())).await.unwrap_err();
    assert!(error.to_string().contains("not balanced"));
    assert!(journals.seen.lock().unwrap().is_none());
}

#[tokio::test]
async fn mixed_currency_entry_is_rejected() {
    let mut cmd = command();
    cmd.lines[1].currency = "USD".to_owned();
    let error = cmd
        .execute(&ctx_with(Arc::new(MockJournals::default())))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("mix currencies"));
}

#[tokio::test]
async fn nine_decimal_places_are_rejected() {
    let mut cmd = command();
    cmd.lines[0].amount = "10.000000001".to_owned();
    cmd.lines[1].amount = "10.000000001".to_owned();
    let error = cmd
        .execute(&ctx_with(Arc::new(MockJournals::default())))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("8 decimal places"));
}

#[tokio::test]
async fn zero_negative_and_missing_side_are_rejected() {
    for amount in ["0.00", "-1.00"] {
        let mut cmd = command();
        cmd.lines[0].amount = amount.to_owned();
        cmd.lines[1].amount = amount.to_owned();
        assert!(cmd
            .execute(&ctx_with(Arc::new(MockJournals::default())))
            .await
            .is_err());
    }

    let mut cmd = command();
    cmd.lines[1].entry_type = "Debit".to_owned();
    assert!(cmd
        .execute(&ctx_with(Arc::new(MockJournals::default())))
        .await
        .is_err());
}

#[tokio::test]
async fn missing_permission_is_rejected_before_the_store() {
    let journals = Arc::new(MockJournals::default());
    let ctx = context(
        &["unrelated.permission"],
        Some(journals.clone()),
        Arc::new(StaticHashKeyProvider::dev()),
    );
    let error = command().execute(&ctx).await.unwrap_err();
    assert_eq!(error.code(), "permission_denied");
    assert!(journals.seen.lock().unwrap().is_none());
}

#[tokio::test]
async fn missing_journal_store_fails_closed() {
    let ctx = context(
        &[REALM_JOURNAL_POST],
        None,
        Arc::new(StaticHashKeyProvider::dev()),
    );
    let error = command().execute(&ctx).await.unwrap_err();
    assert_eq!(error.code(), "configuration_invalid");
}

#[tokio::test]
async fn mismatched_key_id_is_rejected_before_the_store() {
    let journals = Arc::new(MockJournals::default());
    let mut cmd = command();
    cmd.key_id = Some("other-key".to_owned());
    let error = cmd.execute(&ctx_with(journals.clone())).await.unwrap_err();
    assert_eq!(error.code(), "configuration_invalid");
    assert!(journals.seen.lock().unwrap().is_none());
}

#[allow(dead_code)]
fn request_lines(_lines: &[NewJournalLine]) {}
