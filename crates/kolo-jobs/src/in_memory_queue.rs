//! Deterministic in-process queue for tests and single-process embedding.

use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;
use kolo_core::KoloError;

use crate::constants::LEASE_DURATION_MS;
use crate::helpers::{find_job_mut, new_job_id, retry_outcome, validate_new_job};
use crate::{Job, JobQueue, JobState, NewJob};

/// Deterministic in-process queue for tests and single-process embedding.
///
/// It implements the same idempotency and lease rules as the Postgres queue,
/// including a `FOR UPDATE SKIP LOCKED` equivalent: a claim only returns jobs
/// that are due and not currently leased to another caller.
#[derive(Debug, Default)]
pub struct InMemoryJobQueue {
    jobs: Mutex<Vec<Job>>,
}

impl InMemoryJobQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Copy of every job, primarily for assertions and operations tooling.
    pub fn snapshot(&self) -> Vec<Job> {
        self.lock().clone()
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Job>> {
        self.jobs.lock().expect("jobs mutex poisoned")
    }
}

#[async_trait]
impl JobQueue for InMemoryJobQueue {
    async fn enqueue(&self, job: NewJob) -> Result<Job, KoloError> {
        validate_new_job(&job)?;
        let mut jobs = self.lock();
        Ok(insert_idempotent(&mut jobs, job))
    }

    async fn claim(&self, now: i64, limit: usize) -> Result<Vec<Job>, KoloError> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let mut jobs = self.lock();
        Ok(claim_due(&mut jobs, now, limit))
    }

    async fn complete(&self, id: &str) -> Result<(), KoloError> {
        let mut jobs = self.lock();
        let job = find_job_mut(&mut jobs, id)?;
        job.state = JobState::Completed;
        job.lease_until = 0;
        Ok(())
    }

    async fn retry(&self, id: &str, now: i64, backoff_ms: i64) -> Result<(), KoloError> {
        let mut jobs = self.lock();
        let job = find_job_mut(&mut jobs, id)?;

        if job.state == JobState::Completed {
            return Err(KoloError::Conflict(format!(
                "job {id} is already completed"
            )));
        }

        let attempts = job.attempts.saturating_add(1);
        job.attempts = attempts;
        job.lease_until = 0;
        (job.state, job.run_after) = retry_outcome(attempts, job.max_attempts, now, backoff_ms);

        Ok(())
    }

    async fn dead_letter(&self, id: &str) -> Result<(), KoloError> {
        let mut jobs = self.lock();
        let job = find_job_mut(&mut jobs, id)?;
        job.state = JobState::DeadLetter;
        job.lease_until = 0;
        Ok(())
    }
}

/// Return the existing job when the idempotency key is already present.
fn insert_idempotent(jobs: &mut Vec<Job>, job: NewJob) -> Job {
    if let Some(existing) = jobs
        .iter()
        .find(|existing| existing.idempotency_key == job.idempotency_key)
    {
        return existing.clone();
    }

    let queued = pending_job(job);
    jobs.push(queued.clone());
    queued
}

fn pending_job(job: NewJob) -> Job {
    Job {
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
    }
}

/// Lease every claimable job in insertion order, stopping at `limit`.
fn claim_due(jobs: &mut [Job], now: i64, limit: usize) -> Vec<Job> {
    let lease_until = now.saturating_add(LEASE_DURATION_MS);
    let mut claimed = Vec::new();

    for job in jobs {
        if claimed.len() >= limit {
            break;
        }
        if !is_claimable(job, now) {
            continue;
        }

        job.state = JobState::Leased;
        job.lease_until = lease_until;
        claimed.push(job.clone());
    }

    claimed
}

fn is_claimable(job: &Job, now: i64) -> bool {
    matches!(job.state, JobState::Pending | JobState::Leased)
        && job.run_after <= now
        && job.lease_until <= now
}
