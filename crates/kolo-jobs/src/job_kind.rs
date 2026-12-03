//! The enumeration of durable work kinds.

use std::fmt;

use kolo_core::KoloError;
use serde::{Deserialize, Serialize};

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
