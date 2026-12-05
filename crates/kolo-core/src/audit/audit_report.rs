use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    pub entries_checked: usize,
    pub lines_checked: usize,
    pub failures: Vec<AuditFailure>,
    /// Per-band results. Empty for a pure single-band verification so existing
    /// callers and wire payloads are unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<ChainBandReport>,
}

impl AuditReport {
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }

    /// Aggregate independent band reports into one ledger-wide report.
    pub fn combine_bands(bands: Vec<ChainBandReport>, lines_checked: usize) -> Self {
        let entries_checked = bands.iter().map(|band| band.entries).sum();
        let failures = bands
            .iter()
            .flat_map(|band| band.failures.iter().cloned())
            .collect();
        Self {
            entries_checked,
            lines_checked,
            failures,
            bands,
        }
    }
}
