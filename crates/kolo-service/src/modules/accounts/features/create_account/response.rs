//! Response body for [`super::handler`]'s action.

use kolo_core::{AccountType, LedgerId, Timestamp};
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
    pub metadata_json: Option<String>,
    pub allow_negative_balance: bool,
    pub allow_contra_normal_posting: bool,
    pub minimum_balance: Option<kolo_core::Money>,
    pub created_at: Timestamp,
}
