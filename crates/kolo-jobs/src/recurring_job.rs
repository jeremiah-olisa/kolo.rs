//! Scheduled definitions owned by the Rust outbox.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{Cron, CronError, JobKind, NewJob, Schedule, Weekday};

/// One scheduled definition. [`Schedule::Boot`] runs once when the process
/// starts; [`Schedule::Cron`] is a five-field standard cron expression.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringJob {
    pub kind: JobKind,
    pub schedule: Schedule,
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
            schedule: Schedule::at_boot(),
            idempotency_key_prefix: "schema_validate".into(),
            payload: json!({ "source": "boot" }),
            max_attempts: 2,
        },
        RecurringJob {
            kind: JobKind::SnapshotVerify,
            schedule: seed_cron(Cron::hourly_at(0)),
            idempotency_key_prefix: "snapshot_verify".into(),
            payload: json!({ "scope": "all" }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::SnapshotRebuild,
            schedule: seed_cron(Cron::weekly_on(Weekday::Sunday, 2, 0)),
            idempotency_key_prefix: "snapshot_rebuild".into(),
            payload: json!({ "scope": "all", "force": false }),
            max_attempts: 3,
        },
        RecurringJob {
            kind: JobKind::SnapshotDriftReport,
            schedule: seed_cron(Cron::daily_at(4, 0)),
            idempotency_key_prefix: "snapshot_drift_report".into(),
            payload: json!({ "scope": "all" }),
            max_attempts: 3,
        },
        RecurringJob {
            kind: JobKind::IntegrityVerify,
            schedule: seed_cron(Cron::daily_at(3, 0)),
            idempotency_key_prefix: "integrity_verify".into(),
            payload: json!({ "scope": "all" }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::AuditChainVerify,
            schedule: seed_cron(Cron::daily_at(3, 30)),
            idempotency_key_prefix: "audit_chain_verify".into(),
            payload: json!({ "scope": "all" }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::PeriodRollover,
            schedule: seed_cron(Cron::monthly_on(1, 0, 0)),
            idempotency_key_prefix: "period_rollover".into(),
            payload: json!({ "months_ahead": 3 }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::ClosePeriod,
            schedule: seed_cron(Cron::monthly_on(1, 1, 0)),
            idempotency_key_prefix: "close_period".into(),
            payload: json!({ "strategy": "previous_month" }),
            max_attempts: 5,
        },
        RecurringJob {
            kind: JobKind::OutboundWebhook,
            schedule: seed_cron(Ok(Cron::every_minute())),
            idempotency_key_prefix: "outbound_webhook".into(),
            payload: json!({ "batch": 50 }),
            max_attempts: 10,
        },
        RecurringJob {
            kind: JobKind::IdempotencyCleanup,
            schedule: seed_cron(Cron::daily_at(5, 0)),
            idempotency_key_prefix: "idempotency_cleanup".into(),
            payload: json!({ "retain_days": 30 }),
            max_attempts: 3,
        },
        RecurringJob {
            kind: JobKind::KeyRotationDrill,
            schedule: seed_cron(Cron::monthly_on(1, 6, 0)),
            idempotency_key_prefix: "key_rotation_drill".into(),
            payload: json!({ "dry_run": true }),
            max_attempts: 2,
        },
        RecurringJob {
            kind: JobKind::AuditArchiveExport,
            schedule: seed_cron(Cron::monthly_on(1, 7, 0)),
            idempotency_key_prefix: "audit_archive_export".into(),
            payload: json!({ "format": "jsonl" }),
            max_attempts: 3,
        },
        RecurringJob {
            kind: JobKind::CorpusReplay,
            schedule: seed_cron(Cron::weekly_on(Weekday::Monday, 8, 0)),
            idempotency_key_prefix: "corpus_replay".into(),
            payload: json!({ "corpus": "differential" }),
            max_attempts: 2,
        },
    ]
}

/// Seeds are compile-time-constant schedules; a bad one is a programming error.
fn seed_cron(cron: Result<Cron, CronError>) -> Schedule {
    Schedule::Cron(cron.expect("seeded cron schedule must be valid"))
}
