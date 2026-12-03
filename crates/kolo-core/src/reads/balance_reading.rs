use super::*;
use crate::domain::{ids::LedgerId, money::Money};
use crate::records::AccountType;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceReading {
    pub account_id: LedgerId,
    pub account_type: AccountType,
    /// Inclusive sequence prefix the reading represents.
    pub through_sequence: i64,
    /// Net movement, debit-positive. This is what a snapshot stores.
    pub net_debit_positive: Money,
    /// Natural balance for the account type (credit-normal accounts flipped).
    pub natural_balance: Money,
    pub source: BalanceSource,
    /// Sequence of the snapshot used, if any.
    pub snapshot_sequence: Option<i64>,
    /// Lines summed after the snapshot (0 when the authoritative path ran).
    pub delta_lines: u64,
}
