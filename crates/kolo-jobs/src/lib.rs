//! Durable, Rust-native background work for Kolo.
//!
//! This crate is deliberately outside `kolo-core` and `kolo-service`: a job is
//! orchestration around ledger operations, never a second ledger writer. A
//! worker can call a v1 operation through the dispatcher, but it can never
//! mutate journal entries, lines, hashes or periods directly.
//!
//! The Postgres implementation is an outbox-style queue. Enqueue is idempotent
//! on `idempotency_key`; claim uses `FOR UPDATE SKIP LOCKED`, so several
//! workers can run the same queue safely. Delivery is at-least-once, therefore
//! every handler must be idempotent.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use kolo_core::KoloError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

pub use tokio::sync::oneshot;

/// How long a claimed job is leased to one worker before another worker may
/// reclaim it. Long-running handlers should keep their work shorter than this,
/// or make themselves safely restartable.
pub const LEASE_DURATION_MS: i64 = 30_000;

/// Base delay used by the worker when a handler fails. Retries grow
/// exponentially from this value.
pub const RETRY_BACKOFF_MS: i64 = 1_000;

/// Jobs processed in one claim round.
pub const CLAIM_BATCH_SIZE: usize = 16;

const JOB_TABLE: &str = "finance.\"KoloJobs\"";

const JOB_COLUMNS: &str = r#"id, kind, tenant::text AS tenant, payload::text AS payload,
    idempotency_key, attempts, max_attempts, run_after, lease_until, state"#;

const CREATE_SCHEMA: &str = "CREATE SCHEMA IF NOT EXISTS finance";

const CREATE_TABLE: &str = r#"
CREATE TABLE IF NOT EXISTS finance."KoloJobs" (
    id text PRIMARY KEY,
    kind text NOT NULL,
    tenant uuid NULL,
    payload jsonb NOT NULL,
    idempotency_key text NOT NULL UNIQUE,
    attempts integer NOT NULL DEFAULT 0,
    max_attempts integer NOT NULL DEFAULT 5,
    run_after bigint NOT NULL,
    lease_until bigint NOT NULL DEFAULT 0,
    state text NOT NULL DEFAULT 'pending',
    created_at timestamptz NOT NULL DEFAULT now()
)"#;

const CREATE_CLAIM_INDEX: &str = r#"
CREATE INDEX IF NOT EXISTS "IX_KoloJobs_claim"
    ON finance."KoloJobs" (state, run_after, lease_until, id)
"#;

/// Every kind of durable work the Rust outbox knows about.
///
/// The enum is the contract: adding a variant requires a handler, a seed or
/// schedule, and a test. C#/Hangfire may schedule overlapping legacy work
/// during the transition, but it must never write the ledger alongside Rust.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    SnapshotRebuild,
    SnapshotVerify,
    IntegrityVerify,
    AuditChainVerify,
    PeriodRollover,
    ClosePeriod,
    OutboundWebhook,
    SchemaValidate,
    SnapshotDriftReport,
    IdempotencyCleanup,
    KeyRotationDrill,
    AuditArchiveExport,
    CorpusReplay,
}

impl JobKind {
    pub const ALL: [JobKind; 13] = [
        JobKind::SnapshotRebuild,
        JobKind::SnapshotVerify,
        JobKind::IntegrityVerify,
        JobKind::AuditChainVerify,
        JobKind::PeriodRollover,
        JobKind::ClosePeriod,
        JobKind::OutboundWebhook,
        JobKind::SchemaValidate,
        JobKind::SnapshotDriftReport,
        JobKind::IdempotencyCleanup,
        JobKind::KeyRotationDrill,
        JobKind::AuditArchiveExport,
        JobKind::CorpusReplay,
    ];

    /// Stable text stored in `finance."KoloJobs".kind`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SnapshotRebuild => "snapshot_rebuild",
            Self::SnapshotVerify => "snapshot_verify",
            Self::IntegrityVerify => "integrity_verify",
            Self::AuditChainVerify => "audit_chain_verify",
            Self::PeriodRollover => "period_rollover",
            Self::ClosePeriod => "close_period",
            Self::OutboundWebhook => "outbound_webhook",
            Self::SchemaValidate => "schema_validate",
            Self::SnapshotDriftReport => "snapshot_drift_report",
            Self::IdempotencyCleanup => "idempotency_cleanup",
            Self::KeyRotationDrill => "key_rotation_drill",
            Self::AuditArchiveExport => "audit_archive_export",
            Self::CorpusReplay => "corpus_replay",
        }
    }

    /// Parse the text form, rejecting drift instead of silently dropping rows.
    pub fn parse(value: &str) -> Result<Self, KoloError> {
        match value {
            "snapshot_rebuild" => Ok(Self::SnapshotRebuild),
            "snapshot_verify" => Ok(Self::SnapshotVerify),
            "integrity_verify" => Ok(Self::IntegrityVerify),
            "audit_chain_verify" => Ok(Self::AuditChainVerify),
            "period_rollover" => Ok(Self::PeriodRollover),
            "close_period" => Ok(Self::ClosePeriod),
            "outbound_webhook" => Ok(Self::OutboundWebhook),
            "schema_validate" => Ok(Self::SchemaValidate),
            "snapshot_drift_report" => Ok(Self::SnapshotDriftReport),
            "idempotency_cleanup" => Ok(Self::IdempotencyCleanup),
            "key_rotation_drill" => Ok(Self::KeyRotationDrill),
            "audit_archive_export" => Ok(Self::AuditArchiveExport),
            "corpus_replay" => Ok(Self::CorpusReplay),
            other => Err(KoloError::Validation(format!("unknown job kind {other:?}"))),
        }
    }
}

impl fmt::Display for JobKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Lifecycle of a durable job. `Leased` is still retryable after the lease
/// expires; `Completed` and `DeadLetter` are terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Pending,
    Leased,
    Completed,
    DeadLetter,
}

impl JobState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Leased => "leased",
            Self::Completed => "completed",
            Self::DeadLetter => "dead_letter",
        }
    }

    pub fn parse(value: &str) -> Result<Self, KoloError> {
        match value {
            "pending" => Ok(Self::Pending),
            "leased" => Ok(Self::Leased),
            "completed" => Ok(Self::Completed),
            "dead_letter" => Ok(Self::DeadLetter),
            other => Err(KoloError::Validation(format!(
                "unknown job state {other:?}"
            ))),
        }
    }
}

/// A persisted job. `tenant` is nullable because single-tenant deployments do
/// not have an organisation scope; when present it is the organisation id and
/// must match the tenant the handler's action runs under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub kind: JobKind,
    pub tenant: Option<String>,
    pub payload: Value,
    pub idempotency_key: String,
    pub attempts: u16,
    pub max_attempts: u16,
    pub run_after: i64,
    pub lease_until: i64,
    pub state: JobState,
}

/// Input to [`JobQueue::enqueue`]. The queue assigns `id`, `attempts`, state
/// and the initial lease.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewJob {
    pub kind: JobKind,
    pub tenant: Option<String>,
    pub payload: Value,
    pub idempotency_key: String,
    pub max_attempts: u16,
    pub run_after: i64,
}

impl NewJob {
    /// Create a job that is due immediately with the default retry budget.
    pub fn new(kind: JobKind, idempotency_key: impl Into<String>) -> Self {
        Self {
            kind,
            tenant: None,
            payload: Value::Null,
            idempotency_key: idempotency_key.into(),
            max_attempts: 5,
            run_after: 0,
        }
    }

    pub fn with_tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }

    pub fn with_payload(mut self, payload: Value) -> Self {
        self.payload = payload;
        self
    }

    pub fn with_max_attempts(mut self, max_attempts: u16) -> Self {
        self.max_attempts = max_attempts;
        self
    }

    pub fn run_after(mut self, run_after: i64) -> Self {
        self.run_after = run_after;
        self
    }
}

/// Queue boundary used by the worker. Implementations must be safe to call
/// from several workers at once.
#[async_trait]
pub trait JobQueue: Send + Sync {
    async fn enqueue(&self, job: NewJob) -> Result<Job, KoloError>;
    async fn claim(&self, now: i64, limit: usize) -> Result<Vec<Job>, KoloError>;
    async fn complete(&self, id: &str) -> Result<(), KoloError>;
    async fn retry(&self, id: &str, now: i64, backoff_ms: i64) -> Result<(), KoloError>;
    async fn dead_letter(&self, id: &str) -> Result<(), KoloError>;
}

#[derive(Debug, Default)]
struct InMemoryInner {
    jobs: Vec<Job>,
}

/// Deterministic in-process queue for tests and single-process embedding.
///
/// It implements the same idempotency and lease rules as the Postgres queue,
/// including a `FOR UPDATE SKIP LOCKED` equivalent: a claim only returns jobs
/// that are due and not currently leased to another caller.
#[derive(Debug, Default)]
pub struct InMemoryJobQueue {
    inner: Mutex<InMemoryInner>,
}

impl InMemoryJobQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Copy of every job, primarily for assertions and operations tooling.
    pub fn snapshot(&self) -> Vec<Job> {
        self.inner.lock().expect("jobs mutex poisoned").jobs.clone()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("jobs mutex poisoned").jobs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[async_trait]
impl JobQueue for InMemoryJobQueue {
    async fn enqueue(&self, job: NewJob) -> Result<Job, KoloError> {
        validate_new_job(&job)?;

        let mut inner = self.inner.lock().expect("jobs mutex poisoned");
        if let Some(existing) = inner
            .jobs
            .iter()
            .find(|existing| existing.idempotency_key == job.idempotency_key)
        {
            return Ok(existing.clone());
        }

        let queued = Job {
            id: new_job_id(),
            kind: job.kind,
            tenant: job.tenant,
            payload: job.payload,
            idempotency_key: job.idempotency_key,
            attempts: 0,
            max_attempts: job.max_attempts,
            run_after: job.run_after,
            lease_until: 0,
            state: JobState::Pending,
        };
        inner.jobs.push(queued.clone());
        Ok(queued)
    }

    async fn claim(&self, now: i64, limit: usize) -> Result<Vec<Job>, KoloError> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let mut inner = self.inner.lock().expect("jobs mutex poisoned");
        let lease_until = now.saturating_add(LEASE_DURATION_MS);
        let mut claimed = Vec::new();

        for job in &mut inner.jobs {
            if claimed.len() >= limit {
                break;
            }

            let claimable = matches!(job.state, JobState::Pending | JobState::Leased)
                && job.run_after <= now
                && job.lease_until <= now;
            if !claimable {
                continue;
            }

            job.state = JobState::Leased;
            job.lease_until = lease_until;
            claimed.push(job.clone());
        }

        Ok(claimed)
    }

    async fn complete(&self, id: &str) -> Result<(), KoloError> {
        let mut inner = self.inner.lock().expect("jobs mutex poisoned");
        let job = find_job_mut(&mut inner.jobs, id)?;
        job.state = JobState::Completed;
        job.lease_until = 0;
        Ok(())
    }

    async fn retry(&self, id: &str, now: i64, backoff_ms: i64) -> Result<(), KoloError> {
        let mut inner = self.inner.lock().expect("jobs mutex poisoned");
        let job = find_job_mut(&mut inner.jobs, id)?;

        if job.state == JobState::Completed {
            return Err(KoloError::Conflict(format!(
                "job {id} is already completed"
            )));
        }

        let attempts = job.attempts.saturating_add(1);
        job.attempts = attempts;
        job.lease_until = 0;

        if attempts >= job.max_attempts {
            job.state = JobState::DeadLetter;
            job.run_after = now;
        } else {
            job.state = JobState::Pending;
            job.run_after = now.saturating_add(exponential_backoff(backoff_ms, attempts));
        }

        Ok(())
    }

    async fn dead_letter(&self, id: &str) -> Result<(), KoloError> {
        let mut inner = self.inner.lock().expect("jobs mutex poisoned");
        let job = find_job_mut(&mut inner.jobs, id)?;
        job.state = JobState::DeadLetter;
        job.lease_until = 0;
        Ok(())
    }
}

fn find_job_mut<'a>(jobs: &'a mut [Job], id: &str) -> Result<&'a mut Job, KoloError> {
    jobs.iter_mut()
        .find(|job| job.id == id)
        .ok_or_else(|| KoloError::NotFound(format!("job {id}")))
}

fn validate_new_job(job: &NewJob) -> Result<(), KoloError> {
    if job.idempotency_key.trim().is_empty() {
        return Err(KoloError::Validation(
            "job idempotency_key must not be empty".into(),
        ));
    }
    if job.max_attempts == 0 {
        return Err(KoloError::Validation(
            "job max_attempts must be greater than zero".into(),
        ));
    }
    Ok(())
}

fn exponential_backoff(base_ms: i64, attempts: u16) -> i64 {
    let exponent = attempts.saturating_sub(1).min(30) as u32;
    let factor = 1_i64.checked_shl(exponent).unwrap_or(i64::MAX);
    base_ms.max(0).saturating_mul(factor)
}

fn new_job_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let counter = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("job-{}-{counter}", now_ms())
}

fn now_ms() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(millis).unwrap_or(i64::MAX)
}

/// Postgres-backed outbox queue.
///
/// This type owns a `sqlx::PgPool` and only ever touches
/// `finance."KoloJobs"`. It has no ledger write path and no access to the
/// `kolo-service` registry.
#[derive(Clone, Debug)]
pub struct PostgresJobQueue {
    pool: PgPool,
}

impl PostgresJobQueue {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Connect with the same database URL the ledger uses and ensure the job
    /// table exists. DDL is idempotent.
    pub async fn connect(database_url: &str) -> Result<Self, KoloError> {
        let pool = PgPool::connect(database_url).await.map_err(store_error)?;
        let queue = Self::new(pool);
        queue.ensure_schema().await?;
        Ok(queue)
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Idempotent schema bootstrap. Safe to run on every boot.
    pub async fn ensure_schema(&self) -> Result<(), KoloError> {
        for statement in [CREATE_SCHEMA, CREATE_TABLE, CREATE_CLAIM_INDEX] {
            sqlx::query(statement)
                .execute(&self.pool)
                .await
                .map_err(store_error)?;
        }
        Ok(())
    }
}

#[async_trait]
impl JobQueue for PostgresJobQueue {
    async fn enqueue(&self, job: NewJob) -> Result<Job, KoloError> {
        validate_new_job(&job)?;

        let id = new_job_id();
        let payload = serde_json::to_string(&job.payload)?;
        let sql = format!(
            r#"INSERT INTO {JOB_TABLE}
                (id, kind, tenant, payload, idempotency_key, attempts, max_attempts, run_after, lease_until, state)
               VALUES ($1, $2, $3::uuid, $4::jsonb, $5, 0, $6, $7, 0, 'pending')
               ON CONFLICT (idempotency_key) DO NOTHING
               RETURNING {JOB_COLUMNS}"#
        );

        let inserted = sqlx::query(&sql)
            .bind(&id)
            .bind(job.kind.as_str())
            .bind(job.tenant.as_deref())
            .bind(payload)
            .bind(&job.idempotency_key)
            .bind(i32::from(job.max_attempts))
            .bind(job.run_after)
            .fetch_optional(&self.pool)
            .await
            .map_err(store_error)?;

        if let Some(row) = inserted {
            return row_to_job(&row);
        }

        let existing = sqlx::query(&format!(
            r#"SELECT {JOB_COLUMNS} FROM {JOB_TABLE} WHERE idempotency_key = $1"#
        ))
        .bind(&job.idempotency_key)
        .fetch_optional(&self.pool)
        .await
        .map_err(store_error)?
        .ok_or_else(|| {
            KoloError::Store(format!(
                "idempotent enqueue for {:?} returned no row",
                job.idempotency_key
            ))
        })?;

        row_to_job(&existing)
    }

    async fn claim(&self, now: i64, limit: usize) -> Result<Vec<Job>, KoloError> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let lease_until = now.saturating_add(LEASE_DURATION_MS);
        let sql = format!(
            r#"WITH claimed AS (
                   UPDATE {JOB_TABLE}
                   SET state = 'leased', lease_until = $3
                   WHERE id IN (
                       SELECT id FROM {JOB_TABLE}
                       WHERE state IN ('pending', 'leased')
                         AND run_after <= $1
                         AND lease_until <= $1
                       ORDER BY run_after, id
                       LIMIT $2
                       FOR UPDATE SKIP LOCKED
                   )
                   RETURNING *
               )
               SELECT {JOB_COLUMNS} FROM claimed ORDER BY run_after, id"#
        );

        let rows = sqlx::query(&sql)
            .bind(now)
            .bind(limit)
            .bind(lease_until)
            .fetch_all(&self.pool)
            .await
            .map_err(store_error)?;

        rows.iter().map(row_to_job).collect()
    }

    async fn complete(&self, id: &str) -> Result<(), KoloError> {
        let sql = format!(
            r#"UPDATE {JOB_TABLE} SET state = 'completed', lease_until = 0
               WHERE id = $1 RETURNING id"#
        );
        ensure_updated(
            sqlx::query(&sql)
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(store_error)?,
            id,
        )
    }

    async fn retry(&self, id: &str, now: i64, backoff_ms: i64) -> Result<(), KoloError> {
        let state = sqlx::query(&format!(
            r#"SELECT attempts, max_attempts, state FROM {JOB_TABLE} WHERE id = $1"#
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(store_error)?
        .ok_or_else(|| KoloError::NotFound(format!("job {id}")))?;

        let attempts: i32 = state.try_get("attempts").map_err(store_error)?;
        let max_attempts: i32 = state.try_get("max_attempts").map_err(store_error)?;
        let current_state: String = state.try_get("state").map_err(store_error)?;

        if current_state == JobState::Completed.as_str() {
            return Err(KoloError::Conflict(format!(
                "job {id} is already completed"
            )));
        }

        let attempts = u16::try_from(attempts)
            .map_err(|_| KoloError::Store(format!("job {id} attempts out of range")))?
            .saturating_add(1);
        let max_attempts = u16::try_from(max_attempts)
            .map_err(|_| KoloError::Store(format!("job {id} max_attempts out of range")))?;
        let exhausted = attempts >= max_attempts;

        let (next_state, run_after) = if exhausted {
            (JobState::DeadLetter, now)
        } else {
            (
                JobState::Pending,
                now.saturating_add(exponential_backoff(backoff_ms, attempts)),
            )
        };

        let sql = format!(
            r#"UPDATE {JOB_TABLE}
               SET attempts = $2, state = $3, run_after = $4, lease_until = 0
               WHERE id = $1 RETURNING id"#
        );
        ensure_updated(
            sqlx::query(&sql)
                .bind(id)
                .bind(i32::from(attempts))
                .bind(next_state.as_str())
                .bind(run_after)
                .fetch_optional(&self.pool)
                .await
                .map_err(store_error)?,
            id,
        )
    }

    async fn dead_letter(&self, id: &str) -> Result<(), KoloError> {
        let sql = format!(
            r#"UPDATE {JOB_TABLE} SET state = 'dead_letter', lease_until = 0
               WHERE id = $1 RETURNING id"#
        );
        ensure_updated(
            sqlx::query(&sql)
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(store_error)?,
            id,
        )
    }
}

fn ensure_updated(row: Option<PgRow>, id: &str) -> Result<(), KoloError> {
    if row.is_some() {
        Ok(())
    } else {
        Err(KoloError::NotFound(format!("job {id}")))
    }
}

fn row_to_job(row: &PgRow) -> Result<Job, KoloError> {
    let kind: String = row.try_get("kind").map_err(store_error)?;
    let state: String = row.try_get("state").map_err(store_error)?;
    let payload: String = row.try_get("payload").map_err(store_error)?;
    let attempts: i32 = row.try_get("attempts").map_err(store_error)?;
    let max_attempts: i32 = row.try_get("max_attempts").map_err(store_error)?;

    Ok(Job {
        id: row.try_get("id").map_err(store_error)?,
        kind: JobKind::parse(&kind)?,
        tenant: row.try_get("tenant").map_err(store_error)?,
        payload: serde_json::from_str(&payload)?,
        idempotency_key: row.try_get("idempotency_key").map_err(store_error)?,
        attempts: u16::try_from(attempts)
            .map_err(|_| KoloError::Store("jobs store: attempts out of range".into()))?,
        max_attempts: u16::try_from(max_attempts)
            .map_err(|_| KoloError::Store("jobs store: max_attempts out of range".into()))?,
        run_after: row.try_get("run_after").map_err(store_error)?,
        lease_until: row.try_get("lease_until").map_err(store_error)?,
        state: JobState::parse(&state)?,
    })
}

fn store_error(error: sqlx::Error) -> KoloError {
    KoloError::Store(format!("jobs store: {error}"))
}

/// A single handler for a single kind. Handlers receive only a [`Job`]; they
/// have no store, pool or ledger handle, so a handler must call the dispatcher
/// (or another explicit dependency) to do work.
#[async_trait]
pub trait JobHandler: Send + Sync {
    fn kind(&self) -> JobKind;

    fn supports(&self, kind: JobKind) -> bool {
        self.kind() == kind
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError>;
}

#[async_trait]
impl<T> JobHandler for Arc<T>
where
    T: JobHandler + ?Sized,
{
    fn kind(&self) -> JobKind {
        (**self).kind()
    }

    fn supports(&self, kind: JobKind) -> bool {
        (**self).supports(kind)
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        (**self).handle(job).await
    }
}

/// No-op handler used while the real action handlers are being wired. It
/// succeeds without touching the ledger, so the worker loop can run safely on
/// a fresh deployment.
#[derive(Clone, Copy, Debug)]
pub struct NoopJobHandler {
    kind: JobKind,
}

impl NoopJobHandler {
    pub fn new(kind: JobKind) -> Self {
        Self { kind }
    }
}

#[async_trait]
impl JobHandler for NoopJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, _job: Job) -> Result<(), KoloError> {
        Ok(())
    }
}

/// No-op handlers for every seeded kind. Registering these is what lets
/// `kolo-app` start the worker before the real feature handlers land.
pub fn noop_handlers() -> Vec<NoopJobHandler> {
    JobKind::ALL
        .iter()
        .copied()
        .map(NoopJobHandler::new)
        .collect()
}

/// Run the claim/handle loop until `shutdown` is signalled or its sender drops.
///
/// Failure semantics: a handler error calls `retry`, which increments attempts
/// and eventually moves the job to `dead_letter`. A missing handler dead-letters
/// the job immediately. The worker never writes the ledger; only the injected
/// handler can call a ledger operation.
pub async fn run_worker<Q, H>(
    queue: Arc<Q>,
    handlers: Vec<H>,
    poll_interval: Duration,
    mut shutdown: oneshot::Receiver<()>,
) -> Result<(), KoloError>
where
    Q: JobQueue + 'static,
    H: JobHandler + 'static,
{
    loop {
        if shutdown_requested(&mut shutdown) {
            return Ok(());
        }

        let jobs = queue.claim(now_ms(), CLAIM_BATCH_SIZE).await?;

        for job in jobs {
            if shutdown_requested(&mut shutdown) {
                // Leave the lease in place. It expires and is reclaimed with
                // the same attempt count, which is safer than fabricating a
                // retry during shutdown.
                return Ok(());
            }

            let Some(handler) = handlers.iter().find(|handler| handler.supports(job.kind)) else {
                queue.dead_letter(&job.id).await?;
                continue;
            };

            match handler.handle(job.clone()).await {
                Ok(()) => queue.complete(&job.id).await?,
                Err(_) => queue.retry(&job.id, now_ms(), RETRY_BACKOFF_MS).await?,
            }
        }

        if shutdown_requested(&mut shutdown) {
            return Ok(());
        }

        tokio::select! {
            _ = &mut shutdown => return Ok(()),
            _ = tokio::time::sleep(poll_interval) => {}
        }
    }
}

fn shutdown_requested(shutdown: &mut oneshot::Receiver<()>) -> bool {
    match shutdown.try_recv() {
        Ok(()) | Err(oneshot::error::TryRecvError::Closed) => true,
        Err(oneshot::error::TryRecvError::Empty) => false,
    }
}

/// One scheduled definition. `cron` is a five-field standard cron expression,
/// except `"@boot"` which runs once when the process starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringJob {
    pub kind: JobKind,
    pub cron: String,
    pub idempotency_key_prefix: String,
    pub payload: Value,
    pub max_attempts: u16,
}

impl RecurringJob {
    /// Build a concrete enqueue for one occurrence. Callers pass a stable
    /// window (for example `2026-12-03T10`) so a re-run cannot duplicate work.
    pub fn new_job(&self, occurrence: impl Into<String>) -> NewJob {
        NewJob::new(
            self.kind,
            format!("{}:{}", self.idempotency_key_prefix, occurrence.into()),
        )
        .with_payload(self.payload.clone())
        .with_max_attempts(self.max_attempts)
    }
}

/// The schedules owned by the Rust outbox.
///
/// These are seeds, not a second scheduler: an external scheduler may insert
/// the same definitions into `finance."KoloJobs"`, but the Rust worker remains
/// the only process that executes them.
pub fn recurring_jobs() -> Vec<RecurringJob> {
    vec![
        RecurringJob {
            kind: JobKind::SchemaValidate,
            cron: "@boot".into(),
            idempotency_key_prefix: "schema_validate".into(),
            payload: json!({ "source": "boot" }),
            max_attempts: 2,
        },
        RecurringJob {
            kind: JobKind::SnapshotVerify,
            cron: "0 * * * *".into(),
            idempotency_key_prefix: "snapshot_verify".into(),
            payload: json!({ "scope": "all" }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::SnapshotRebuild,
            cron: "0 2 * * 0".into(),
            idempotency_key_prefix: "snapshot_rebuild".into(),
            payload: json!({ "scope": "all", "force": false }),
            max_attempts: 3,
        },
        RecurringJob {
            kind: JobKind::SnapshotDriftReport,
            cron: "0 4 * * *".into(),
            idempotency_key_prefix: "snapshot_drift_report".into(),
            payload: json!({ "scope": "all" }),
            max_attempts: 3,
        },
        RecurringJob {
            kind: JobKind::IntegrityVerify,
            cron: "0 3 * * *".into(),
            idempotency_key_prefix: "integrity_verify".into(),
            payload: json!({ "scope": "all" }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::AuditChainVerify,
            cron: "30 3 * * *".into(),
            idempotency_key_prefix: "audit_chain_verify".into(),
            payload: json!({ "scope": "all" }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::PeriodRollover,
            cron: "0 0 1 * *".into(),
            idempotency_key_prefix: "period_rollover".into(),
            payload: json!({ "months_ahead": 3 }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::ClosePeriod,
            cron: "0 1 1 * *".into(),
            idempotency_key_prefix: "close_period".into(),
            payload: json!({ "strategy": "previous_month" }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::OutboundWebhook,
            cron: "* * * * *".into(),
            idempotency_key_prefix: "outbound_webhook".into(),
            payload: json!({ "batch": 50 }),
            max_attempts: 10,
        },
        RecurringJob {
            kind: JobKind::IdempotencyCleanup,
            cron: "0 5 * * *".into(),
            idempotency_key_prefix: "idempotency_cleanup".into(),
            payload: json!({ "retain_days": 30 }),
            max_attempts: 3,
        },
        RecurringJob {
            kind: JobKind::KeyRotationDrill,
            cron: "0 6 1 * *".into(),
            idempotency_key_prefix: "key_rotation_drill".into(),
            payload: json!({ "dry_run": true }),
            max_attempts: 2,
        },
        RecurringJob {
            kind: JobKind::AuditArchiveExport,
            cron: "0 7 1 * *".into(),
            idempotency_key_prefix: "audit_archive_export".into(),
            payload: json!({ "format": "jsonl" }),
            max_attempts: 3,
        },
        RecurringJob {
            kind: JobKind::CorpusReplay,
            cron: "0 8 * * 1".into(),
            idempotency_key_prefix: "corpus_replay".into(),
            payload: json!({ "corpus": "differential" }),
            max_attempts: 2,
        },
    ]
}
