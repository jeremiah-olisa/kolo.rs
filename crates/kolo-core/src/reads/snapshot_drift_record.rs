use crate::domain::{ids::LedgerId, money::Money};

/// One stored snapshot prefix that does not match a full recompute.
///
/// Drift is evidence only: the caller reports it and never repairs the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotDriftRecord {
    pub book_id: LedgerId,
    pub account_id: LedgerId,
    pub through_sequence: i64,
    /// Balance produced by summing authoritative journal lines.
    pub expected: Money,
    /// Balance stored in the snapshot row.
    pub stored: Money,
    /// Whether the stored `ChainHash` still equals the chain head at
    /// `through_sequence`.
    pub chain_hash_ok: bool,
}
