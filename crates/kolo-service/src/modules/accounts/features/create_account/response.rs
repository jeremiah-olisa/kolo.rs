//! Response body for [`super::handler`]'s action.

use kolo_core::{AccountPostingSides, AccountType, LedgerId, Timestamp};
use serde::Serialize;

/// Result of a successful account creation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateAccountResponse {
    pub id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub is_system: bool,
    #[serde(with = "kolo_core::records::serde_guid_opt")]
    pub parent_account_id: Option<LedgerId>,
    /// Derived hierarchy path (`/1000/1100/`); never accepted from the caller.
    pub path: Option<String>,
    pub metadata_json: Option<String>,
    pub allow_negative_balance: bool,
    pub allow_contra_normal_posting: bool,
    pub minimum_balance: Option<kolo_core::Money>,
    pub maximum_balance: Option<kolo_core::Money>,
    pub minimum_transaction_amount: Option<kolo_core::Money>,
    pub maximum_transaction_amount: Option<kolo_core::Money>,
    pub allowed_posting_sides: AccountPostingSides,
    pub created_at: Timestamp,
}
