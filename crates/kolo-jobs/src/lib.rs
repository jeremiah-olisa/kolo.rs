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

mod constants;
mod cron;
mod cron_error;
mod handler;
mod helpers;
mod in_memory_queue;
mod job;
mod job_kind;
mod job_state;
mod new_job;
mod noop_handler;
mod postgres_queue;
mod queue;
mod recurring_job;
mod schedule;
mod weekday;
mod worker;

pub use tokio::sync::oneshot;

pub use constants::{CLAIM_BATCH_SIZE, LEASE_DURATION_MS, RETRY_BACKOFF_MS};
pub use cron::Cron;
pub use cron_error::CronError;
pub use handler::JobHandler;
pub use in_memory_queue::InMemoryJobQueue;
pub use job::Job;
pub use job_kind::JobKind;
pub use job_state::JobState;
pub use new_job::NewJob;
pub use noop_handler::{noop_handlers, NoopJobHandler};
pub use postgres_queue::PostgresJobQueue;
pub use queue::JobQueue;
pub use recurring_job::{recurring_jobs, RecurringJob};
pub use schedule::Schedule;
pub use weekday::Weekday;
pub use worker::run_worker;
