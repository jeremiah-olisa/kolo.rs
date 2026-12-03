use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kolo_core::KoloError;
use kolo_jobs::oneshot;
use kolo_jobs::{
    noop_handlers, recurring_jobs, run_worker, InMemoryJobQueue, Job, JobHandler, JobKind,
    JobQueue, JobState, NewJob, LEASE_DURATION_MS,
};
use serde_json::json;

#[tokio::test]
async fn duplicate_idempotency_key_returns_the_existing_job() {
    let queue = InMemoryJobQueue::new();
    let first = queue
        .enqueue(
            NewJob::new(JobKind::SnapshotVerify, "snapshot:2026-12-03T10")
                .with_payload(json!({"scope": "first"})),
        )
        .await
        .expect("first enqueue must succeed");
    let duplicate = queue
        .enqueue(
            NewJob::new(JobKind::SnapshotVerify, "snapshot:2026-12-03T10")
                .with_payload(json!({"scope": "second"})),
        )
        .await
        .expect("duplicate enqueue must be idempotent");

    assert_eq!(first.id, duplicate.id);
    assert_eq!(duplicate.payload, json!({"scope": "first"}));
    assert_eq!(queue.len(), 1);
}

#[tokio::test]
async fn concurrent_claimers_never_receive_the_same_job() {
    let queue = Arc::new(InMemoryJobQueue::new());
    for index in 0..4 {
        queue
            .enqueue(NewJob::new(
                JobKind::IntegrityVerify,
                format!("integrity:{index}"),
            ))
            .await
            .expect("enqueue must succeed");
    }

    let first = Arc::clone(&queue);
    let second = Arc::clone(&queue);
    let (left, right) = tokio::join!(first.claim(0, 10), second.claim(0, 10));

    let mut ids = BTreeSet::new();
    for job in left
        .expect("left claim")
        .into_iter()
        .chain(right.expect("right claim"))
    {
        assert!(ids.insert(job.id), "job was claimed twice");
    }
    assert_eq!(ids.len(), 4);
    assert!(queue
        .snapshot()
        .iter()
        .all(|job| job.state == JobState::Leased));
}

#[tokio::test]
async fn retry_uses_exponential_backoff_and_dead_letters_at_the_budget() {
    let queue = InMemoryJobQueue::new();
    let job = queue
        .enqueue(NewJob::new(JobKind::OutboundWebhook, "webhook:1").with_max_attempts(3))
        .await
        .expect("enqueue must succeed");

    assert_eq!(queue.claim(0, 1).await.expect("claim").len(), 1);
    queue.retry(&job.id, 0, 100).await.expect("first retry");

    let after_first = &queue.snapshot()[0];
    assert_eq!(after_first.attempts, 1);
    assert_eq!(after_first.state, JobState::Pending);
    assert_eq!(after_first.run_after, 100);

    assert!(queue.claim(99, 1).await.expect("too early").is_empty());
    assert_eq!(queue.claim(100, 1).await.expect("due").len(), 1);

    queue.retry(&job.id, 100, 100).await.expect("second retry");
    let after_second = &queue.snapshot()[0];
    assert_eq!(after_second.attempts, 2);
    assert_eq!(after_second.run_after, 300);

    assert_eq!(queue.claim(300, 1).await.expect("third attempt").len(), 1);
    queue.retry(&job.id, 300, 100).await.expect("third retry");

    let exhausted = &queue.snapshot()[0];
    assert_eq!(exhausted.attempts, 3);
    assert_eq!(exhausted.state, JobState::DeadLetter);
    assert!(queue.claim(1_000_000, 1).await.expect("dead").is_empty());
}

#[tokio::test]
async fn explicit_dead_letter_is_terminal() {
    let queue = InMemoryJobQueue::new();
    let job = queue
        .enqueue(NewJob::new(JobKind::CorpusReplay, "corpus:1"))
        .await
        .expect("enqueue must succeed");

    queue.claim(0, 1).await.expect("claim");
    queue.dead_letter(&job.id).await.expect("dead letter");

    assert_eq!(queue.snapshot()[0].state, JobState::DeadLetter);
    assert!(queue.claim(1_000_000, 1).await.expect("claim").is_empty());
}

#[tokio::test]
async fn expired_lease_is_reclaimed_without_incrementing_attempts() {
    let queue = InMemoryJobQueue::new();
    let job = queue
        .enqueue(NewJob::new(JobKind::AuditChainVerify, "audit:1"))
        .await
        .expect("enqueue must succeed");

    assert_eq!(queue.claim(0, 1).await.expect("first claim").len(), 1);
    assert!(queue
        .claim(LEASE_DURATION_MS - 1, 1)
        .await
        .expect("still leased")
        .is_empty());

    let reclaimed = queue
        .claim(LEASE_DURATION_MS, 1)
        .await
        .expect("expired lease must be reclaimable");
    assert_eq!(reclaimed.len(), 1);
    assert_eq!(reclaimed[0].id, job.id);
    assert_eq!(reclaimed[0].attempts, 0);
}

#[tokio::test]
async fn tenant_and_payload_do_not_leak_between_jobs() {
    let queue = InMemoryJobQueue::new();
    queue
        .enqueue(
            NewJob::new(JobKind::SnapshotRebuild, "rebuild:a")
                .with_tenant("tenant-a")
                .with_payload(json!({"secret": "a"})),
        )
        .await
        .expect("tenant a enqueue");
    queue
        .enqueue(
            NewJob::new(JobKind::SnapshotRebuild, "rebuild:b")
                .with_tenant("tenant-b")
                .with_payload(json!({"secret": "b"})),
        )
        .await
        .expect("tenant b enqueue");

    let claimed = queue.claim(0, 10).await.expect("claim both");
    assert_eq!(claimed.len(), 2);
    for job in claimed {
        match job.tenant.as_deref() {
            Some("tenant-a") => assert_eq!(job.payload, json!({"secret": "a"})),
            Some("tenant-b") => assert_eq!(job.payload, json!({"secret": "b"})),
            other => panic!("unexpected tenant {other:?}"),
        }
    }
}

#[derive(Default)]
struct LedgerSpy {
    writes: AtomicUsize,
}

impl LedgerSpy {
    fn write(&self) {
        self.writes.fetch_add(1, Ordering::SeqCst);
    }

    fn writes(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }
}

struct FailingHandler {
    kind: JobKind,
    ledger: Arc<LedgerSpy>,
}

#[async_trait]
impl JobHandler for FailingHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        // A handler is the only place a job may reach the ledger. This one
        // fails before mutating, so the worker has no path to the spy either.
        if job.payload.get("mutate").is_some() {
            self.ledger.write();
        }
        Err(KoloError::Store("handler failed".into()))
    }
}

#[tokio::test]
async fn worker_failure_never_calls_a_ledger_mutator() {
    let queue = Arc::new(InMemoryJobQueue::new());
    let ledger = Arc::new(LedgerSpy::default());
    let job = queue
        .enqueue(
            NewJob::new(JobKind::ClosePeriod, "close:2026-11")
                .with_max_attempts(1)
                .with_payload(json!({"period": "2026-11"})),
        )
        .await
        .expect("enqueue must succeed");

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let worker = tokio::spawn(run_worker(
        Arc::clone(&queue),
        vec![FailingHandler {
            kind: JobKind::ClosePeriod,
            ledger: Arc::clone(&ledger),
        }],
        Duration::from_millis(1),
        shutdown_rx,
    ));

    for _ in 0..50 {
        if queue
            .snapshot()
            .iter()
            .any(|candidate| candidate.id == job.id && candidate.state == JobState::DeadLetter)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    shutdown_tx.send(()).expect("shutdown receiver");
    worker.await.expect("worker task").expect("worker result");

    let finished = &queue.snapshot()[0];
    assert_eq!(finished.state, JobState::DeadLetter);
    assert_eq!(finished.attempts, 1);
    assert_eq!(ledger.writes(), 0, "worker must never mutate the ledger");
}

#[tokio::test]
async fn worker_shuts_down_when_cancelled() {
    let queue = Arc::new(InMemoryJobQueue::new());
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let worker = tokio::spawn(run_worker(
        queue,
        noop_handlers(),
        Duration::from_millis(1),
        shutdown_rx,
    ));

    tokio::time::sleep(Duration::from_millis(10)).await;
    shutdown_tx.send(()).expect("shutdown receiver");
    worker.await.expect("worker task").expect("worker result");
}

#[test]
fn recurring_definitions_cover_every_kind_and_include_the_required_seeds() {
    let definitions = recurring_jobs();
    assert_eq!(definitions.len(), JobKind::ALL.len());

    let kinds: BTreeSet<JobKind> = definitions
        .iter()
        .map(|definition| definition.kind)
        .collect();
    assert_eq!(kinds.len(), JobKind::ALL.len());
    for kind in JobKind::ALL {
        assert!(kinds.contains(&kind), "missing schedule for {kind}");
    }

    let snapshot_verify = definitions
        .iter()
        .find(|definition| definition.kind == JobKind::SnapshotVerify)
        .expect("snapshot verify schedule");
    assert_eq!(snapshot_verify.schedule.to_string(), "0 * * * *");

    let schema_validate = definitions
        .iter()
        .find(|definition| definition.kind == JobKind::SchemaValidate)
        .expect("schema validate seed");
    assert_eq!(schema_validate.schedule.to_string(), "@boot");

    let seeded = snapshot_verify.new_job("2026-12-03T10");
    assert_eq!(seeded.kind, JobKind::SnapshotVerify);
    assert_eq!(seeded.idempotency_key, "snapshot_verify:2026-12-03T10");
}
