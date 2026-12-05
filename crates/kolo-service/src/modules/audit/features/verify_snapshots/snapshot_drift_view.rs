//! One drifted snapshot prefix on the wire.

use kolo_core::{LedgerId, Money};
use serde::Serialize;

/// A stored prefix that disagreed with authoritative SQL. Evidence only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotDriftView {
    pub book_id: LedgerId,
    pub account_id: LedgerId,
    pub through_sequence: i64,
    /// Balance produced by summing authoritative journal lines.
    pub expected: Money,
    /// Balance stored in the snapshot row.
    pub stored: Money,
    /// Whether the stored `ChainHash` still matches the chain head.
    pub chain_hash_ok: bool,
}
