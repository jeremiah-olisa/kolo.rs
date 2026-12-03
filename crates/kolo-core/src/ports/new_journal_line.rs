use crate::domain::{ids::LedgerId, money::Money};

/// One line supplied to the write path. IDs and balances are assigned by the
/// store inside the transaction, never by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewJournalLine {
    pub account_id: LedgerId,
    pub amount: Money,
    pub is_debit: bool,
    pub currency: String,
    pub description: Option<String>,
    pub metadata_json: Option<String>,
}
