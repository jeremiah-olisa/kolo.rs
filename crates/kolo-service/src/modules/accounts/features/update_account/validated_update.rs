//! Parsed form of an `accounts.update_account` request.

use kolo_core::{AccountPostingSides, LedgerId, Money};

pub struct ValidatedUpdate {
    pub account_id: LedgerId,
    pub code: Option<String>,
    pub parent_account_id: Option<LedgerId>,
    pub minimum_balance: Option<Money>,
    pub maximum_balance: Option<Money>,
    pub minimum_transaction_amount: Option<Money>,
    pub maximum_transaction_amount: Option<Money>,
    pub allowed_posting_sides: Option<AccountPostingSides>,
    pub clear_minimum_balance: bool,
    pub clear_maximum_balance: bool,
    pub clear_minimum_transaction_amount: bool,
    pub clear_maximum_transaction_amount: bool,
}
