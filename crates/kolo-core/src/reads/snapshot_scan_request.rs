use crate::domain::ids::LedgerId;

/// Optional filters for a read-only snapshot scan.
///
/// The tenant is always supplied by the action context, never by a request
/// body. Every filter is additive: `None` widens the scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotScanRequest {
    pub organisation_id: Option<LedgerId>,
    pub book_id: Option<LedgerId>,
    pub account_id: Option<LedgerId>,
    /// Only stored prefixes at or before this sequence are considered.
    pub through_sequence: Option<i64>,
    /// Upper bound on stored prefixes examined. `None` uses the store default.
    pub sample_size: Option<usize>,
}
