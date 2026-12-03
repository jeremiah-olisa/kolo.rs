//! One fully validated journal line.

use kolo_core::{LedgerId, Money};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedLine {
    pub account_id: LedgerId,
    pub amount: Money,
    pub is_debit: bool,
    pub currency: String,
    pub description: Option<String>,
}
