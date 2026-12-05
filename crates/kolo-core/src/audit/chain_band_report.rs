use super::*;
use crate::domain::ids::LedgerId;
use crate::records::JournalEntryV3;
use serde::{Deserialize, Serialize};

/// Verification result for one hash-chain band.
///
/// A band is either the legacy null-organisation chain or one tenant's chain;
/// sequence numbers restart at 1 inside every band.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainBandReport {
    /// Tenant that owns the band, or `None` for the legacy null band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organisation_id: Option<LedgerId>,
    /// Number of entries checked in this band.
    pub entries: usize,
    /// Failures found in this band only.
    pub failures: Vec<AuditFailure>,
    /// First sequence observed in the band (0 for a legacy-only band).
    pub first_sequence: i64,
    /// Last sequence observed in the band (0 for a legacy-only band).
    pub last_sequence: i64,
    /// `true` when this band produced no failures.
    pub valid: bool,
}

impl ChainBandReport {
    /// Build a band report from a single-band [`AuditReport`].
    pub fn from_report(
        organisation_id: Option<LedgerId>,
        report: &AuditReport,
        entries: &[JournalEntryV3],
    ) -> Self {
        Self {
            organisation_id,
            entries: report.entries_checked,
            failures: report.failures.clone(),
            first_sequence: entries
                .iter()
                .map(|entry| entry.sequence_number)
                .min()
                .unwrap_or(0),
            last_sequence: entries
                .iter()
                .map(|entry| entry.sequence_number)
                .max()
                .unwrap_or(0),
            valid: report.ok(),
        }
    }
}
