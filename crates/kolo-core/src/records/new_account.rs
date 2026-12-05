use super::*;
use crate::domain::{ids::LedgerId, money::Money};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct NewAccount {
    pub id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    /// Attribution copied from the authenticated principal, never from a
    /// request DTO.
    pub created_by_user_id: Option<String>,
    pub currency: String,
    pub parent_account_id: Option<LedgerId>,
    pub metadata_json: Option<String>,
    pub allow_negative_balance: bool,
    pub allow_contra_normal_posting: bool,
    pub minimum_balance: Option<Money>,
    pub maximum_balance: Option<Money>,
    pub minimum_transaction_amount: Option<Money>,
    pub maximum_transaction_amount: Option<Money>,
    pub allowed_posting_sides: AccountPostingSides,
}
