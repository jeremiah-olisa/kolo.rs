//! Shared private helpers: ids, clocks, backoff, validation and row mapping.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kolo_core::KoloError;
use sqlx::postgres::PgRow;
use sqlx::Row;

use crate::{Job, JobKind, JobState, NewJob};

/// Find a queued job by id, or report it as missing.
pub(crate) fn find_job_mut<'a>(jobs: &'a mut [Job], id: &str) -> Result<&'a mut Job, KoloError> {
    jobs.iter_mut()
        .find(|job| job.id == id)
        .ok_or_else(|| KoloError::NotFound(format!("job {id}")))
}

/// Reject requests that could never be stored or retried.
pub(crate) fn validate_new_job(job: &NewJob) -> Result<(), KoloError> {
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

/// `base * 2^(attempts-1)`, capped so the shift and multiply cannot overflow.
pub(crate) fn exponential_backoff(base_ms: i64, attempts: u16) -> i64 {
    let exponent = attempts.saturating_sub(1).min(30) as u32;
    let factor = 1_i64.checked_shl(exponent).unwrap_or(i64::MAX);
    base_ms.max(0).saturating_mul(factor)
}

/// State and run time after one failed attempt, shared by both queues.
pub(crate) fn retry_outcome(
    attempts: u16,
    max_attempts: u16,
    now: i64,
    backoff_ms: i64,
) -> (JobState, i64) {
    if attempts >= max_attempts {
        return (JobState::DeadLetter, now);
    }
    (
        JobState::Pending,
        now.saturating_add(exponential_backoff(backoff_ms, attempts)),
    )
}

/// Process-local unique id; the Postgres primary key enforces global uniqueness.
pub(crate) fn new_job_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let counter = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("job-{}-{counter}", now_ms())
}

pub(crate) fn now_ms() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(millis).unwrap_or(i64::MAX)
}

/// Map one selected row onto a [`Job`], rejecting unparseable text columns.
pub(crate) fn row_to_job(row: &PgRow) -> Result<Job, KoloError> {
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

pub(crate) fn store_error(error: sqlx::Error) -> KoloError {
    KoloError::Store(format!("jobs store: {error}"))
}

/// A statement that updates no row means the id does not exist.
pub(crate) fn ensure_updated(row: Option<PgRow>, id: &str) -> Result<(), KoloError> {
    if row.is_some() {
        Ok(())
    } else {
        Err(KoloError::NotFound(format!("job {id}")))
    }
}
