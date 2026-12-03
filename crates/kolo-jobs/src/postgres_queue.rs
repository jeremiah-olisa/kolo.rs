//! Postgres-backed outbox queue.

use async_trait::async_trait;
use kolo_core::KoloError;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

use crate::constants::{
    claim_jobs_sql, complete_job_sql, dead_letter_job_sql, insert_job_sql,
    select_job_by_idempotency_key_sql, select_retry_state_sql, update_retry_sql, LEASE_DURATION_MS,
    SCHEMA_STATEMENTS,
};
use crate::helpers::{
    ensure_updated, new_job_id, retry_outcome, row_to_job, store_error, validate_new_job,
};
use crate::{Job, JobQueue, JobState, NewJob};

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
        for statement in SCHEMA_STATEMENTS {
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

        let Some(row) = self.insert_job(&job).await? else {
            return self.find_by_idempotency_key(&job.idempotency_key).await;
        };

        row_to_job(&row)
    }

    async fn claim(&self, now: i64, limit: usize) -> Result<Vec<Job>, KoloError> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = self.claim_rows(now, limit).await?;
        rows.iter().map(row_to_job).collect()
    }

    async fn complete(&self, id: &str) -> Result<(), KoloError> {
        self.update_state(&complete_job_sql(), id).await
    }

    async fn retry(&self, id: &str, now: i64, backoff_ms: i64) -> Result<(), KoloError> {
        let (attempts, max_attempts, state) = self.load_retry_state(id).await?;

        if state == JobState::Completed.as_str() {
            return Err(KoloError::Conflict(format!(
                "job {id} is already completed"
            )));
        }

        let attempts = next_attempts(id, attempts)?;
        let max_attempts = retry_budget(id, max_attempts)?;
        let (next_state, run_after) = retry_outcome(attempts, max_attempts, now, backoff_ms);

        self.store_retry(id, attempts, next_state, run_after).await
    }

    async fn dead_letter(&self, id: &str) -> Result<(), KoloError> {
        self.update_state(&dead_letter_job_sql(), id).await
    }
}

impl PostgresJobQueue {
    async fn insert_job(&self, job: &NewJob) -> Result<Option<PgRow>, KoloError> {
        let id = new_job_id();
        let payload = serde_json::to_string(&job.payload)?;

        sqlx::query(&insert_job_sql())
            .bind(&id)
            .bind(job.kind.as_str())
            .bind(job.tenant.as_deref())
            .bind(payload)
            .bind(&job.idempotency_key)
            .bind(i32::from(job.max_attempts))
            .bind(job.run_after)
            .fetch_optional(&self.pool)
            .await
            .map_err(store_error)
    }

    async fn find_by_idempotency_key(&self, key: &str) -> Result<Job, KoloError> {
        let row = sqlx::query(&select_job_by_idempotency_key_sql())
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(store_error)?
            .ok_or_else(|| {
                KoloError::Store(format!("idempotent enqueue for {key:?} returned no row"))
            })?;

        row_to_job(&row)
    }

    async fn claim_rows(&self, now: i64, limit: i64) -> Result<Vec<PgRow>, KoloError> {
        let lease_until = now.saturating_add(LEASE_DURATION_MS);

        sqlx::query(&claim_jobs_sql())
            .bind(now)
            .bind(limit)
            .bind(lease_until)
            .fetch_all(&self.pool)
            .await
            .map_err(store_error)
    }

    async fn load_retry_state(&self, id: &str) -> Result<(i32, i32, String), KoloError> {
        let row = sqlx::query(&select_retry_state_sql())
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(store_error)?
            .ok_or_else(|| KoloError::NotFound(format!("job {id}")))?;

        let attempts = row.try_get("attempts").map_err(store_error)?;
        let max_attempts = row.try_get("max_attempts").map_err(store_error)?;
        let state = row.try_get("state").map_err(store_error)?;
        Ok((attempts, max_attempts, state))
    }

    async fn store_retry(
        &self,
        id: &str,
        attempts: u16,
        next_state: JobState,
        run_after: i64,
    ) -> Result<(), KoloError> {
        let row = sqlx::query(&update_retry_sql())
            .bind(id)
            .bind(i32::from(attempts))
            .bind(next_state.as_str())
            .bind(run_after)
            .fetch_optional(&self.pool)
            .await
            .map_err(store_error)?;

        ensure_updated(row, id)
    }

    async fn update_state(&self, sql: &str, id: &str) -> Result<(), KoloError> {
        let row = sqlx::query(sql)
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(store_error)?;

        ensure_updated(row, id)
    }
}

/// Increment a stored attempt counter, rejecting values outside `u16`.
fn next_attempts(id: &str, attempts: i32) -> Result<u16, KoloError> {
    let attempts = u16::try_from(attempts)
        .map_err(|_| KoloError::Store(format!("job {id} attempts out of range")))?;
    Ok(attempts.saturating_add(1))
}

/// Convert the stored retry budget, rejecting values outside `u16`.
fn retry_budget(id: &str, max_attempts: i32) -> Result<u16, KoloError> {
    u16::try_from(max_attempts)
        .map_err(|_| KoloError::Store(format!("job {id} max_attempts out of range")))
}
