use super::SnapshotDriftRecord;

/// Result of a read-only scan over stored balance snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotVerificationReport {
    /// Number of stored prefixes examined.
    pub checked: usize,
    /// True only when every examined prefix matched its full recompute.
    pub ok: bool,
    /// Drifted prefixes, in scan order. Empty when `ok` is true.
    pub drift: Vec<SnapshotDriftRecord>,
}

impl SnapshotVerificationReport {
    /// No snapshot rows matched the scan filters.
    pub fn empty() -> Self {
        Self {
            checked: 0,
            ok: true,
            drift: Vec::new(),
        }
    }
}
