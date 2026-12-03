//! The queue boundary used by the worker.

use async_trait::async_trait;
use kolo_core::KoloError;

use crate::{Job, NewJob};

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
