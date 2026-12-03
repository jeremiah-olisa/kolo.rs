use std::sync::{Arc, Mutex};

use super::list_journal_entries::ListJournalEntriesQuery;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::{
    AuditSink, Clock, IdSource, KoloStore, LedgerReadStore, NoopAuditSink, StaticAuthz,
};
use kolo_core::reads::{
    BalanceQuery, BalanceReading, BalanceSnapshot, JournalFilter, JournalPage, JournalPageRequest,
    JournalSortField, SortDirection,
};
use kolo_core::records::{
    Account, JournalEntryV3, NewAccount, Principal, REALM_JOURNAL_READ, REALM_REPORT_READ,
};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Timestamp};

struct NoopStore;

#[async_trait]
impl KoloStore for NoopStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Store("not used".into()))
    }
}

#[derive(Default)]
struct MockReads {
    seen: Mutex<Vec<JournalPageRequest>>,
}

#[async_trait]
impl LedgerReadStore for MockReads {
    async fn read_balance(&self, _query: BalanceQuery) -> Result<BalanceReading, KoloError> {
        Err(KoloError::Store("not used".into()))
    }

    async fn list_journal_entries(
        &self,
        request: JournalPageRequest,
    ) -> Result<JournalPage<JournalEntryV3>, KoloError> {
        self.seen
            .lock()
            .expect("query mutex poisoned")
            .push(request.clone());
        Ok(JournalPage {
            items: vec![entry(1)],
            total_count: 1,
            page_size: request.capped_page_size(),
            has_previous: false,
            has_next: false,
            next_reference: None,
            previous_reference: None,
        })
    }

    async fn upsert_balance_snapshot(&self, _snapshot: BalanceSnapshot) -> Result<(), KoloError> {
        Ok(())
    }
}

fn entry(sequence: i64) -> JournalEntryV3 {
    JournalEntryV3 {
        id: None,
        hash: None,
        sequence_number: sequence,
        reference: format!("REF-{sequence}"),
        description: "entry".into(),
        previous_hash: "GENESIS".into(),
        source: "API".into(),
        is_reversal: false,
        signature_version: kolo_core::hash::SIGNATURE_VERSION.into(),
        organisation_id: None,
        book_id: LedgerId::ZERO,
        key_id: None,
        created_by_user_id: "u".into(),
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

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
    }
}

struct FixedIds;
impl IdSource for FixedIds {
    fn new_id(&self) -> LedgerId {
        LedgerId::ZERO
    }
}

fn context(granted: &[&str], reads: Option<Arc<dyn LedgerReadStore>>) -> ActionContext {
    context_for_tenant(None, granted, reads)
}

fn context_for_tenant(
    organisation_id: Option<LedgerId>,
    granted: &[&str],
    reads: Option<Arc<dyn LedgerReadStore>>,
) -> ActionContext {
    ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal: Principal::new(LedgerId::ZERO, organisation_id)
            .with_permissions(granted.iter().copied()),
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

fn request() -> JournalPageRequest {
    JournalPageRequest {
        filter: JournalFilter {
            sequence_from: Some(10),
            sequence_to: Some(20),
            ..JournalFilter::default()
        },
        sort: JournalSortField::EntryDate,
        direction: SortDirection::Descending,
        page_size: 20,
        reference_cursor: None,
    }
}

#[tokio::test]
async fn filters_and_sort_reach_the_read_port_unchanged() {
    let reads = Arc::new(MockReads::default());
    let page = ListJournalEntriesQuery(request())
        .execute(&context(&[REALM_REPORT_READ], Some(reads.clone())))
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].sequence_number, 1);
    let seen = reads.seen.lock().unwrap();
    assert_eq!(seen[0].filter.sequence_from, Some(10));
    assert_eq!(seen[0].sort, JournalSortField::EntryDate);
    assert_eq!(seen[0].direction, SortDirection::Descending);
}

#[tokio::test]
async fn the_tenant_overrides_a_client_supplied_organisation() {
    let reads = Arc::new(MockReads::default());
    let mut request = request();
    request.filter.organisation_id = Some(LedgerId::from_bytes([0x7F; 16]));

    let tenant = LedgerId::from_bytes([0x42; 16]);
    ListJournalEntriesQuery(request)
        .execute(&context_for_tenant(
            Some(tenant),
            &[REALM_REPORT_READ],
            Some(reads.clone()),
        ))
        .await
        .unwrap();

    let seen = reads.seen.lock().unwrap();
    assert_eq!(
        seen[0].filter.organisation_id,
        Some(tenant),
        "the principal's tenant must win over a caller-supplied filter"
    );
}

#[tokio::test]
async fn journal_read_permission_is_sufficient() {
    let reads = Arc::new(MockReads::default());
    ListJournalEntriesQuery(request())
        .execute(&context(&[REALM_JOURNAL_READ], Some(reads)))
        .await
        .unwrap();
}

#[tokio::test]
async fn missing_permission_is_rejected_before_the_store() {
    let reads = Arc::new(MockReads::default());
    let error = ListJournalEntriesQuery(request())
        .execute(&context(&["unrelated.permission"], Some(reads.clone())))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "permission_denied");
    assert!(reads.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn missing_read_port_fails_closed() {
    let error = ListJournalEntriesQuery(request())
        .execute(&context(&[REALM_REPORT_READ], None))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "configuration_invalid");
}
