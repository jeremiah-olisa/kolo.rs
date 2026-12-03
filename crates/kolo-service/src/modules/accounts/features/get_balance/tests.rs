use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::{
    AuditSink, Clock, IdSource, KoloStore, LedgerReadStore, NoopAuditSink, StaticAuthz,
};
use kolo_core::reads::{
    BalanceMode, BalanceQuery, BalanceReading, BalanceSnapshot, BalanceSource, JournalPage,
    JournalPageRequest,
};
use kolo_core::records::{
    Account, JournalEntryV3, NewAccount, Principal, REALM_ACCOUNT_MANAGE, REALM_REPORT_READ,
};
use kolo_core::{AccountType, KoloError, LedgerConfig, LedgerId, Money, Timestamp};

use super::command::GetBalanceCommand;

const ACCOUNT: LedgerId = LedgerId::from_bytes([0x11; 16]);
const BOOK: LedgerId = LedgerId::from_bytes([0x22; 16]);

#[derive(Default)]
struct NoopStore;

#[async_trait]
impl KoloStore for NoopStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Store("not used".into()))
    }
}

#[derive(Default)]
struct MockReads {
    seen: Mutex<Vec<BalanceQuery>>,
}

#[async_trait]
impl LedgerReadStore for MockReads {
    async fn read_balance(&self, query: BalanceQuery) -> Result<BalanceReading, KoloError> {
        self.seen
            .lock()
            .expect("query mutex poisoned")
            .push(query.clone());
        let snapshot = query.mode == BalanceMode::Snapshot && query.book_id.is_some();
        Ok(BalanceReading {
            account_id: query.account_id,
            account_type: AccountType::Liability,
            through_sequence: query.through_sequence.unwrap_or(7),
            net_debit_positive: Money::parse("10.00000000").unwrap(),
            natural_balance: Money::parse("-10.00000000").unwrap(),
            source: if snapshot {
                BalanceSource::Snapshot
            } else {
                BalanceSource::Authoritative
            },
            snapshot_sequence: snapshot.then_some(5),
            delta_lines: if snapshot { 2 } else { 7 },
        })
    }

    async fn list_journal_entries(
        &self,
        request: JournalPageRequest,
    ) -> Result<JournalPage<JournalEntryV3>, KoloError> {
        Ok(JournalPage::empty(request.capped_page_size()))
    }

    async fn upsert_balance_snapshot(&self, _snapshot: BalanceSnapshot) -> Result<(), KoloError> {
        Ok(())
    }
}

fn context(granted: &[&str], reads: Option<Arc<dyn LedgerReadStore>>) -> ActionContext {
    ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal: Principal::new(LedgerId::ZERO, None).with_permissions(granted.iter().copied()),
        clock: Arc::new(FixedClock),
        ids: Arc::new(FixedIds),
        authz: Arc::new(StaticAuthz::allow(granted.iter().copied())),
        audit: Arc::new(NoopAuditSink) as Arc<dyn AuditSink>,
        store: Arc::new(NoopStore) as Arc<dyn KoloStore>,
        reads,
        journals: None,
        audits: None,
        periods: None,
        hash_keys: Arc::new(kolo_core::ports::StaticHashKeyProvider::dev()),
    }
}

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_nanos(0)
    }
}

struct FixedIds;
impl IdSource for FixedIds {
    fn new_id(&self) -> LedgerId {
        LedgerId::ZERO
    }
}

fn command(mode: BalanceMode) -> GetBalanceCommand {
    GetBalanceCommand {
        account_id: ACCOUNT.to_string(),
        book_id: Some(BOOK.to_string()),
        mode,
        through_sequence: Some(7),
    }
}

#[tokio::test]
async fn snapshot_mode_uses_the_read_port_and_reports_its_source() {
    let reads = Arc::new(MockReads::default());
    let response = command(BalanceMode::Snapshot)
        .execute(&context(&[REALM_REPORT_READ], Some(reads.clone())))
        .await
        .unwrap();

    assert_eq!(response.mode, "snapshot");
    assert_eq!(response.snapshot_sequence, Some(5));
    assert_eq!(response.delta_lines, 2);
    assert_eq!(response.balance, Money::parse("-10.00000000").unwrap());
    assert_eq!(reads.seen.lock().unwrap()[0].mode, BalanceMode::Snapshot);
}

#[tokio::test]
async fn authoritative_mode_keeps_the_existing_csharp_semantics() {
    let response = command(BalanceMode::Authoritative)
        .execute(&context(
            &[REALM_ACCOUNT_MANAGE],
            Some(Arc::new(MockReads::default())),
        ))
        .await
        .unwrap();
    assert_eq!(response.mode, "authoritative");
    assert_eq!(response.snapshot_sequence, None);
}

#[tokio::test]
async fn snapshot_without_a_book_falls_back_to_authoritative() {
    let reads = Arc::new(MockReads::default());
    let mut cmd = command(BalanceMode::Snapshot);
    cmd.book_id = None;
    let response = cmd
        .execute(&context(&[REALM_REPORT_READ], Some(reads.clone())))
        .await
        .unwrap();
    assert_eq!(response.mode, "authoritative");
    assert_eq!(
        reads.seen.lock().unwrap()[0].mode,
        BalanceMode::Authoritative
    );
}

#[tokio::test]
async fn missing_read_port_fails_closed() {
    let error = command(BalanceMode::Snapshot)
        .execute(&context(&[REALM_REPORT_READ], None))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "configuration_invalid");
}

#[tokio::test]
async fn missing_permission_is_rejected_before_the_store() {
    let reads = Arc::new(MockReads::default());
    let error = command(BalanceMode::Snapshot)
        .execute(&context(&["unrelated.permission"], Some(reads.clone())))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "permission_denied");
    assert!(reads.seen.lock().unwrap().is_empty());
}
