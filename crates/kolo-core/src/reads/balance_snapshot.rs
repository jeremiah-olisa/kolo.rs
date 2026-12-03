use crate::domain::{ids::LedgerId, money::Money};
use serde::{Deserialize, Serialize};

/// One immutable snapshot prefix. `chain_hash` anchors the snapshot to the
/// hash chain at `through_sequence` so drift can be detected, never repaired.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceSnapshot {
    pub organisation_id: Option<LedgerId>,
    pub book_id: LedgerId,
    pub account_id: LedgerId,
    pub through_sequence: i64,
    pub net_debit_positive: Money,
    pub chain_hash: String,
}
