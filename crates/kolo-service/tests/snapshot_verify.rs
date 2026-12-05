//! `audit.verify_snapshots` operation tests (`T-SNAP-010`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kolo_core::ports::{
    KoloStore, LedgerReadStore, MonotonicIdSource, NoopAuditSink, StaticAuthz,
    StaticHashKeyProvider, SystemClock,
};
use kolo_core::reads::{
    BalanceQuery, BalanceReading, BalanceSnapshot, JournalPage, JournalPageRequest,
    SnapshotDriftRecord, SnapshotScanRequest, SnapshotVerificationReport,
};
use kolo_core::records::{Account, NewAccount, Principal, REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::{ActionContext, KoloError, LedgerConfig, LedgerId, Money};
use kolo_service::{default_ledger, Ledger};
use serde_json::{json, Value};

const BOOK: LedgerId = LedgerId::from_bytes([0x11; 16]);
const ACCOUNT: LedgerId = LedgerId::from_bytes([0x22; 16]);

#[derive(Default)]
struct WriteProbe {
    writes: AtomicUsize,
}

#[async_trait]
impl KoloStore for WriteProbe {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Err(KoloError::Store("write path must not run".to_owned()))
    }
}

#[derive(Default)]
struct SnapshotReads {
    requests: Mutex<Vec<SnapshotScanRequest>>,
    report: Mutex<Option<SnapshotVerificationReport>>,
}

#[async_trait]
impl LedgerReadStore for SnapshotReads {
    async fn read_balance(&self, query: BalanceQuery) -> Result<BalanceReading, KoloError> {
        Err(KoloError::Store(format!(
            "unexpected balance read for {}",
            query.account_id
        )))
    }

    async fn list_journal_entries(
        &self,
        request: JournalPageRequest,
    ) -> Result<JournalPage<kolo_core::records::JournalEntryV3>, KoloError> {
        Ok(JournalPage::empty(request.capped_page_size()))
    }

    async fn upsert_balance_snapshot(&self, _snapshot: BalanceSnapshot) -> Result<(), KoloError> {
        Err(KoloError::Store(
            "verify_snapshots must not write".to_owned(),
        ))
    }

    async fn verify_snapshots(
        &self,
        request: SnapshotScanRequest,
    ) -> Result<SnapshotVerificationReport, KoloError> {
        self.requests.lock().expect("mutex").push(request);
        Ok(self
            .report
            .lock()
            .expect("mutex")
            .clone()
            .unwrap_or_else(SnapshotVerificationReport::empty))
    }
}

fn ledger(perms: &[&str], reads: Arc<SnapshotReads>, writes: Arc<WriteProbe>) -> Ledger {
    let context = ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal: Principal::new(LedgerId::ZERO, Some(LedgerId::ZERO))
            .with_permissions(perms.iter().copied()),
        clock: Arc::new(SystemClock),
        ids: Arc::new(MonotonicIdSource::default()),
        authz: Arc::new(StaticAuthz::allow(perms.iter().copied())),
        audit: Arc::new(NoopAuditSink),
        store: writes,
        reads: Some(reads),
        journals: None,
        audits: None,
        periods: None,
        hash_keys: Arc::new(StaticHashKeyProvider::dev()),
    };
    default_ledger(context).expect("default_ledger must build")
}

#[tokio::test]
async fn t_snap_010_operation_is_registered_and_returns_the_drift_report() {
    let reads = Arc::new(SnapshotReads::default());
    *reads.report.lock().expect("mutex") = Some(SnapshotVerificationReport {
        checked: 2,
        ok: false,
        drift: vec![SnapshotDriftRecord {
            book_id: BOOK,
            account_id: ACCOUNT,
            through_sequence: 10,
            expected: Money::parse("100.00000000").expect("money"),
            stored: Money::parse("99.00000000").expect("money"),
            chain_hash_ok: false,
        }],
    });
    let writes = Arc::new(WriteProbe::default());
    let ledger = ledger(&[REALM_REPORT_READ], reads.clone(), writes.clone());

    assert!(
        ledger.operations().contains(&"audit.verify_snapshots"),
        "the operation must be registered"
    );

    let response = ledger
        .call(
            "audit.verify_snapshots",
            json!({ "sampleSize": 5, "throughSequence": 10 }),
        )
        .await
        .expect("read-only operation must succeed");

    let expected: Value = json!({
        "checked": 2,
        "ok": false,
        "drift": [{
            "bookId": BOOK.to_string(),
            "accountId": ACCOUNT.to_string(),
            "throughSequence": 10,
            "expected": "100.00000000",
            "stored": "99.00000000",
            "chainHashOk": false
        }]
    });
    assert_eq!(response, expected);

    let requests = reads.requests.lock().expect("mutex");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].organisation_id, Some(LedgerId::ZERO));
    assert_eq!(requests[0].through_sequence, Some(10));
    assert_eq!(requests[0].sample_size, Some(5));
    assert_eq!(
        writes.writes.load(Ordering::SeqCst),
        0,
        "read-only operation must not call the write store"
    );
}

#[tokio::test]
async fn t_snap_010_unknown_operation_stays_not_found() {
    let ledger = ledger(
        &[REALM_REPORT_READ],
        Arc::new(SnapshotReads::default()),
        Arc::new(WriteProbe::default()),
    );
    let error = ledger
        .call("audit.verify_snapshots_v2", json!({}))
        .await
        .expect_err("unknown operation must fail");
    assert_eq!(error.code(), "not_found");
}

#[tokio::test]
async fn t_snap_010_report_read_or_journal_read_implies_access() {
    for permission in [REALM_REPORT_READ, REALM_JOURNAL_READ] {
        let ledger = ledger(
            &[permission],
            Arc::new(SnapshotReads::default()),
            Arc::new(WriteProbe::default()),
        );
        ledger
            .call("audit.verify_snapshots", json!({}))
            .await
            .unwrap_or_else(|error| panic!("{permission} must imply access, got {error:?}"));
    }
}

#[tokio::test]
async fn t_snap_010_unrelated_permission_is_denied_before_the_store() {
    let reads = Arc::new(SnapshotReads::default());
    let ledger = ledger(
        &["finance.admin"],
        reads.clone(),
        Arc::new(WriteProbe::default()),
    );
    let error = ledger
        .call("audit.verify_snapshots", json!({}))
        .await
        .expect_err("unrelated permission must be denied");
    assert_eq!(error.code(), "permission_denied");
    assert!(reads.requests.lock().expect("mutex").is_empty());
}

#[tokio::test]
async fn t_snap_010_empty_scan_reports_ok() {
    let ledger = ledger(
        &[REALM_REPORT_READ],
        Arc::new(SnapshotReads::default()),
        Arc::new(WriteProbe::default()),
    );
    let response = ledger
        .call("audit.verify_snapshots", json!({}))
        .await
        .expect("empty scan must succeed");
    assert_eq!(response, json!({"checked": 0, "ok": true, "drift": []}));
}
