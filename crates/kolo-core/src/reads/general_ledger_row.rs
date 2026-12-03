use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralLedgerRow {
    pub entry_id: LedgerId,
    pub sequence_number: i64,
    pub entry_date: Timestamp,
    pub reference: String,
    pub description: String,
    pub account_id: LedgerId,
    pub amount: Money,
    pub is_debit: bool,
    pub currency: String,
    pub balance_before: Money,
    pub balance_after: Money,
}
