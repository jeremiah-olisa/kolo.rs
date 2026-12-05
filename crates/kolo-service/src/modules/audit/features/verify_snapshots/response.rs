//! Response body for [`super::handler`]'s action.

use serde::Serialize;

use super::snapshot_drift_view::SnapshotDriftView;

/// Read-only snapshot scan result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotVerificationResponse {
    /// Number of stored prefixes examined.
    pub checked: usize,
    /// True only when every examined prefix matched its full recompute.
    pub ok: bool,
    /// Drifted prefixes. Empty when `ok` is true.
    pub drift: Vec<SnapshotDriftView>,
}
