//! Response body for [`super::handler`]'s action.

use kolo_core::LedgerId;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GetBalanceResponse {
    pub account_id: LedgerId,
    pub account_type: kolo_core::AccountType,
    pub through_sequence: i64,
    pub net_debit_positive: kolo_core::Money,
    pub balance: kolo_core::Money,
    pub mode: &'static str,
    pub snapshot_sequence: Option<i64>,
    pub delta_lines: u64,
}
