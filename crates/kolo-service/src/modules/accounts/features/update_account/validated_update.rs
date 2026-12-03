//! Parsed form of an `accounts.update_account` request.

use kolo_core::{LedgerId, Money};

pub struct ValidatedUpdate {
    pub account_id: LedgerId,
    pub minimum_balance: Option<Money>,
    pub clear_minimum_balance: bool,
}
