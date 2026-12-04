//! Keyset pagination and cursor-abuse tests (`T-PAG-001..010`).
//!
//! Uses an in-memory `LedgerReadStore` mock because `kolo-service` is
//! provider-agnostic and does not depend on `kolo-store-postgres` or `sqlx`.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kolo_core::ports::{
    KoloStore, LedgerReadStore, MonotonicIdSource, NoopAuditSink, StaticAuthz,
    StaticHashKeyProvider, SystemClock,
};
use kolo_core::reads::{
    BalanceQuery, BalanceReading, BalanceSnapshot, JournalCursor, JournalPage, JournalPageRequest,
    SortDirection,
};
use kolo_core::records::{Account, JournalEntryV3, NewAccount, Principal, REALM_REPORT_READ};
use kolo_core::{ActionContext, KoloError, LedgerConfig, LedgerId, Timestamp, MAX_PAGE_SIZE};
use kolo_service::v2::LedgerV2;
use kolo_service::{default_ledger, Ledger};
use serde_json::json;

const TENANT_A: &str = "11111111-1111-1111-1111-111111111111";
const TENANT_B: &str = "22222222-2222-2222-2222-222222222222";
const BOOK_ID: &str = "33333333-3333-3333-3333-333333333333";

struct NoopStore;

#[async_trait]
impl KoloStore for NoopStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Store("noop".to_owned()))
    }
}

#[derive(Default)]
struct InMemoryReadStore {
    entries: Mutex<Vec<JournalEntryV3>>,
}

impl InMemoryReadStore {
    fn seed(&self, entries: Vec<JournalEntryV3>) {
        *self.entries.lock().expect("mutex") = entries;
    }

    fn push(&self, entry: JournalEntryV3) {
        self.entries.lock().expect("mutex").push(entry);
    }
}

#[async_trait]
impl LedgerReadStore for InMemoryReadStore {
    async fn read_balance(&self, _query: BalanceQuery) -> Result<BalanceReading, KoloError> {
        Err(KoloError::Store("not used".to_owned()))
    }

    async fn list_journal_entries(
        &self,
        request: JournalPageRequest,
    ) -> Result<JournalPage<JournalEntryV3>, KoloError> {
        request.filter.validate()?;
        let cursor = request.cursor()?;
        if let Some(ref c) = cursor {
            c.entry_timestamp()?;
        }

        let page_size = request.capped_page_size();
        let tenant = request.filter.organisation_id;

        let mut rows: Vec<JournalEntryV3> = self
            .entries
            .lock()
            .expect("mutex")
            .iter()
            .filter(|e| tenant.is_none() || e.organisation_id == tenant)
            .cloned()
            .collect();

        // Sort deterministically by (entry_date, sequence_number) ascending, then reverse if Descending.
        rows.sort_by_key(|e| (e.entry_date, e.sequence_number));
        if request.direction == SortDirection::Descending {
            rows.reverse();
        }

        let total_count = rows.len();

        let filtered: Vec<JournalEntryV3> = match cursor {
            Some(c) => {
                let ts = c.entry_timestamp()?;
                let seq = c.sequence_number;
                rows.into_iter()
                    .filter(|e| match request.direction {
                        SortDirection::Ascending => (e.entry_date, e.sequence_number) > (ts, seq),
                        SortDirection::Descending => (e.entry_date, e.sequence_number) < (ts, seq),
                    })
                    .collect()
            }
            None => rows,
        };

        let has_next = filtered.len() > page_size;
        let items: Vec<JournalEntryV3> = filtered.into_iter().take(page_size).collect();
        let has_previous = cursor_present(&request);

        let next_reference = if has_next {
            items
                .last()
                .map(|last| JournalCursor::new(last.entry_date, last.sequence_number).encode())
                .transpose()?
        } else {
            None
        };

        let previous_reference = if has_previous {
            items
                .first()
                .map(|first| JournalCursor::new(first.entry_date, first.sequence_number).encode())
                .transpose()?
        } else {
            None
        };

        Ok(JournalPage {
            items,
            total_count,
            page_size,
            has_previous,
            has_next,
            next_reference,
            previous_reference,
        })
    }

    async fn upsert_balance_snapshot(&self, _snapshot: BalanceSnapshot) -> Result<(), KoloError> {
        Ok(())
    }
}

fn cursor_present(req: &JournalPageRequest) -> bool {
    req.reference_cursor
        .as_deref()
        .is_some_and(|s| !s.is_empty())
}

fn make_entry(org_id: Option<LedgerId>, seq: i64, secs_offset: i64) -> JournalEntryV3 {
    let ts = Timestamp::from_unix_nanos((secs_offset as i128) * 1_000_000_000);
    JournalEntryV3 {
        id: Some(LedgerId::from_bytes((seq as u128).to_be_bytes())),
        hash: Some(format!("{seq:064x}")),
        sequence_number: seq,
        reference: format!("REF-{seq}"),
        description: format!("entry {seq}"),
        previous_hash: "GENESIS".to_owned(),
        source: "API".to_owned(),
        is_reversal: false,
        signature_version: kolo_core::hash::SIGNATURE_VERSION.to_owned(),
        organisation_id: org_id,
        book_id: LedgerId::parse_dotnet_str(BOOK_ID).expect("valid uuid"),
        key_id: Some("dev".to_owned()),
        created_by_user_id: "user-1".to_owned(),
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
        lines: Vec::new(),
        metadata: None,
    }
}

fn build_ledger(org_id: Option<LedgerId>, reads: Arc<InMemoryReadStore>) -> Ledger {
    let ctx = ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal: Principal::new(LedgerId::ZERO, org_id).with_permissions([REALM_REPORT_READ]),
        clock: Arc::new(SystemClock),
        ids: Arc::new(MonotonicIdSource::default()),
        authz: Arc::new(StaticAuthz::allow(["__token__"])),
        audit: Arc::new(NoopAuditSink),
        store: Arc::new(NoopStore),
        reads: Some(reads),
        journals: None,
        audits: None,
        periods: None,
        hash_keys: Arc::new(StaticHashKeyProvider::dev()),
    };
    default_ledger(ctx).expect("default_ledger must build")
}

#[tokio::test]
async fn t_pag_001_offset_and_limit_refused_on_list_journal_entries() {
    let reads = Arc::new(InMemoryReadStore::default());
    let ledger = build_ledger(None, reads);
    let v2 = LedgerV2::new(ledger);

    for key in ["offset", "page", "pageSize", "page_size", "skip", "take"] {
        let mut body = json!({ "filter": {} });
        body.as_object_mut()
            .unwrap()
            .insert(key.to_owned(), json!(10));
        let err = v2
            .reads()
            .ledger_page(body, None)
            .await
            .expect_err(&format!("key {key:?} must be rejected"));
        assert!(
            matches!(err, KoloError::Validation(_)),
            "expected Validation for {key:?}, got {err:?}"
        );
    }
}

#[tokio::test]
async fn t_pag_002_page_size_bounds_are_clamped_and_negative_refused() {
    let reads = Arc::new(InMemoryReadStore::default());
    let org = LedgerId::parse_dotnet_str(TENANT_A).unwrap();
    reads.seed((1..=150).map(|i| make_entry(Some(org), i, i)).collect());
    let ledger = build_ledger(Some(org), reads);

    // page_size = 0 -> clamped to 1
    let res = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "page_size": 0 }),
        )
        .await
        .expect("page_size 0 must succeed with clamp");
    assert_eq!(res["page_size"], json!(1));
    assert_eq!(res["items"].as_array().unwrap().len(), 1);

    // page_size = 1000 -> clamped to MAX_PAGE_SIZE (100)
    let res = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "page_size": 1000 }),
        )
        .await
        .expect("page_size 1000 must succeed with clamp");
    assert_eq!(res["page_size"], json!(MAX_PAGE_SIZE));
    assert!(res["page_size"].as_u64().unwrap() <= 100);
    assert_eq!(res["items"].as_array().unwrap().len(), 100);

    // page_size = -1 -> Serialization / Validation error, never panics
    let err = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "page_size": -1 }),
        )
        .await
        .expect_err("negative page_size must be rejected");
    assert!(matches!(
        err,
        KoloError::Validation(_) | KoloError::Serialization(_)
    ));
}

#[tokio::test]
async fn t_pag_004_to_006_malformed_cursors_return_validation_never_panic() {
    let reads = Arc::new(InMemoryReadStore::default());
    let ledger = build_ledger(None, reads);

    let bad_cursors = [
        // T-PAG-004: invalid base64
        "not-base64!",
        // T-PAG-005: valid base64 of "not json"
        "bm90IGpzb24=",
        // T-PAG-006: valid base64 of {"EntryDate":123} (wrong field types / missing field)
        "eyJFbnRyeURhdGUiOjEyM30=",
    ];

    for bad in bad_cursors {
        let err = ledger
            .call(
                "reporting.list_journal_entries",
                json!({ "filter": {}, "reference_cursor": bad }),
            )
            .await
            .expect_err(&format!("bad cursor {bad:?} must fail"));
        assert!(
            matches!(err, KoloError::Validation(_)),
            "expected Validation for {bad:?}, got {err:?}"
        );
    }

    // Also test valid JSON cursor with unparseable EntryDate timestamp.
    let bad_ts_cursor = JournalCursor {
        entry_date: "not-a-dotnet-timestamp".to_owned(),
        sequence_number: 1,
    }
    .encode()
    .unwrap();
    let err = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "reference_cursor": bad_ts_cursor }),
        )
        .await
        .expect_err("invalid cursor timestamp must fail");
    assert!(matches!(err, KoloError::Validation(_)));
}

#[tokio::test]
async fn t_pag_003_and_007_valid_cursor_round_trip_and_concurrent_insert() {
    let reads = Arc::new(InMemoryReadStore::default());
    let org = LedgerId::parse_dotnet_str(TENANT_A).unwrap();
    reads.seed((1..=5).map(|i| make_entry(Some(org), i, i * 10)).collect());
    let ledger = build_ledger(Some(org), reads.clone());

    // Page 1 (Asc, size 2) -> sequences [1, 2]
    let p1 = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "direction": "ascending", "page_size": 2 }),
        )
        .await
        .expect("page 1");
    let seqs1: Vec<i64> = p1["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["sequence_number"].as_i64().unwrap())
        .collect();
    assert_eq!(seqs1, vec![1, 2]);
    assert_eq!(p1["has_next"], json!(true));
    let cursor1 = p1["next_reference"].as_str().unwrap().to_owned();

    // Simulate concurrent insert of sequence 6 at a later timestamp while paginating.
    reads.push(make_entry(Some(org), 6, 60));

    // Page 2 -> sequences [3, 4] (no duplicates, no skipped items)
    let p2 = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "direction": "ascending", "page_size": 2, "reference_cursor": cursor1 }),
        )
        .await
        .expect("page 2");
    let seqs2: Vec<i64> = p2["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["sequence_number"].as_i64().unwrap())
        .collect();
    assert_eq!(seqs2, vec![3, 4]);
    let cursor2 = p2["next_reference"].as_str().unwrap().to_owned();

    // Page 3 -> sequences [5, 6]
    let p3 = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "direction": "ascending", "page_size": 2, "reference_cursor": cursor2 }),
        )
        .await
        .expect("page 3");
    let seqs3: Vec<i64> = p3["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["sequence_number"].as_i64().unwrap())
        .collect();
    assert_eq!(seqs3, vec![5, 6]);
    assert_eq!(p3["has_next"], json!(false));
}

#[tokio::test]
async fn t_pag_008_to_010_cross_tenant_tampered_future_and_backward_from_first_page() {
    let reads = Arc::new(InMemoryReadStore::default());
    let org_a = LedgerId::parse_dotnet_str(TENANT_A).unwrap();
    let org_b = LedgerId::parse_dotnet_str(TENANT_B).unwrap();

    reads.seed(vec![
        make_entry(Some(org_a), 1, 10),
        make_entry(Some(org_a), 2, 20),
        make_entry(Some(org_b), 10, 100),
    ]);

    let ledger_a = build_ledger(Some(org_a), reads.clone());
    let ledger_b = build_ledger(Some(org_b), reads);

    // T-PAG-008: Cursor obtained from Tenant A used by Tenant B never leaks Tenant A's rows.
    let p1_a = ledger_a
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "direction": "ascending", "page_size": 1 }),
        )
        .await
        .unwrap();
    let cursor_a = p1_a["next_reference"].as_str().unwrap();

    let p_b = ledger_b
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "direction": "ascending", "page_size": 10, "reference_cursor": cursor_a }),
        )
        .await
        .unwrap();
    let items_b = p_b["items"].as_array().unwrap();
    assert_eq!(items_b.len(), 1);
    assert_eq!(items_b[0]["sequence_number"], json!(10));

    // T-PAG-009: Tampered sequence / future date cursor returns empty page cleanly.
    let future_cursor = JournalCursor::new(
        Timestamp::from_unix_nanos(9_999_999_999 * 1_000_000_000),
        999_999,
    )
    .encode()
    .unwrap();
    let future_page = ledger_a
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "direction": "ascending", "page_size": 10, "reference_cursor": future_cursor }),
        )
        .await
        .expect("future cursor must not panic");
    assert_eq!(future_page["items"].as_array().unwrap().len(), 0);
    assert_eq!(future_page["has_next"], json!(false));

    // T-PAG-010: Backward from first page (Desc with cursor before first item) returns empty cleanly.
    let before_first = JournalCursor::new(Timestamp::UNIX_EPOCH, 0)
        .encode()
        .unwrap();
    let back_page = ledger_a
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": {}, "direction": "descending", "page_size": 10, "reference_cursor": before_first }),
        )
        .await
        .expect("backward from first page must not panic");
    assert_eq!(back_page["items"].as_array().unwrap().len(), 0);
}
