//! The claim/handle loop.

use std::sync::Arc;
use std::time::Duration;

use kolo_core::KoloError;
use tokio::sync::oneshot;

use crate::constants::{CLAIM_BATCH_SIZE, RETRY_BACKOFF_MS};
use crate::helpers::now_ms;
use crate::{Job, JobHandler, JobQueue};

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
        if run_batch(queue.as_ref(), &handlers, jobs, &mut shutdown).await? {
            return Ok(());
        }

        if shutdown_requested(&mut shutdown) {
            return Ok(());
        }

        if wait_for_next_poll(&mut shutdown, poll_interval).await {
            return Ok(());
        }
    }
}

/// Handle one claimed batch. Returns `true` when shutdown interrupted it.
async fn run_batch<Q, H>(
    queue: &Q,
    handlers: &[H],
    jobs: Vec<Job>,
    shutdown: &mut oneshot::Receiver<()>,
) -> Result<bool, KoloError>
where
    Q: JobQueue,
    H: JobHandler,
{
    for job in jobs {
        if shutdown_requested(shutdown) {
            // Leave the lease in place. It expires and is reclaimed with the
            // same attempt count, which is safer than fabricating a retry
            // during shutdown.
            return Ok(true);
        }

        run_one(queue, handlers, job).await?;
    }

    Ok(false)
}

/// Route one job to its handler and record the outcome.
async fn run_one<Q, H>(queue: &Q, handlers: &[H], job: Job) -> Result<(), KoloError>
where
    Q: JobQueue,
    H: JobHandler,
{
    let Some(handler) = handlers.iter().find(|handler| handler.supports(job.kind)) else {
        return queue.dead_letter(&job.id).await;
    };

    match handler.handle(job.clone()).await {
        Ok(()) => queue.complete(&job.id).await,
        Err(_) => queue.retry(&job.id, now_ms(), RETRY_BACKOFF_MS).await,
    }
}

/// Sleep until the next poll. Returns `true` when shutdown wins the race.
async fn wait_for_next_poll(shutdown: &mut oneshot::Receiver<()>, poll_interval: Duration) -> bool {
    tokio::select! {
        _ = &mut *shutdown => true,
        _ = tokio::time::sleep(poll_interval) => false,
    }
}

fn shutdown_requested(shutdown: &mut oneshot::Receiver<()>) -> bool {
    match shutdown.try_recv() {
        Ok(()) | Err(oneshot::error::TryRecvError::Closed) => true,
        Err(oneshot::error::TryRecvError::Empty) => false,
    }
}
