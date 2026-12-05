use crate::domain::ids::LedgerId;
use crate::records::JournalEntryV3;

/// One tenant's journal entries, ready for independent chain verification.
///
/// Bands are returned by [`crate::ports::LedgerAuditStore::load_all_bands`]:
/// one per organisation plus the legacy null band.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditBand {
    pub organisation_id: Option<LedgerId>,
    pub entries: Vec<JournalEntryV3>,
}
