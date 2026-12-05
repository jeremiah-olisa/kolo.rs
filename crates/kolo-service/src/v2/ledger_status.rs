//! Preflight report returned by [`crate::v2::LedgerV2::ensure_ready`].

use serde::Serialize;

/// Preflight report. It is intentionally shaped like the existing health body
/// so callers do not need a second status model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LedgerStatus {
    pub status: String,
    pub ready: bool,
    pub degraded: bool,
    pub operations: Vec<String>,
    pub missing_operations: Vec<String>,
    pub warnings: Vec<String>,
    /// Audit-write failure mode. Mirrors C# `LedgerOptions.AuditFailureIsFatal`.
    pub audit_failure_is_fatal: bool,
}
