use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
use crate::records::AccountType;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRow {
    #[serde(with = "crate::records::serde_guid")]
    pub id: LedgerId,
    #[serde(with = "crate::records::serde_guid_opt")]
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub is_system: bool,
    /// Parent account for chart hierarchy, when one was set.
    #[serde(default, with = "crate::records::serde_guid_opt")]
    pub parent_account_id: Option<LedgerId>,
    /// Raw metadata JSON, so a filter can be applied without a second call.
    #[serde(default)]
    pub metadata_json: Option<String>,
    pub allow_negative_balance: bool,
    pub allow_contra_normal_posting: bool,
    #[serde(default)]
    pub minimum_balance: Option<Money>,
    #[serde(with = "crate::records::serde_timestamp")]
    pub created_at: Timestamp,
    #[serde(with = "crate::records::serde_timestamp")]
    pub updated_at: Timestamp,
}
