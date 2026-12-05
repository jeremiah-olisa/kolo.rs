use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
use crate::records::{AccountPostingSides, AccountType};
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
    /// Derived hierarchy path (`/1000/1100/`), computed by the store.
    #[serde(default)]
    pub path: Option<String>,
    /// Raw metadata JSON, so a filter can be applied without a second call.
    #[serde(default)]
    pub metadata_json: Option<String>,
    pub allow_negative_balance: bool,
    pub allow_contra_normal_posting: bool,
    #[serde(default)]
    pub minimum_balance: Option<Money>,
    /// Natural-direction ceiling; `None` means no cap.
    #[serde(default, alias = "maximumBalance")]
    pub maximum_balance: Option<Money>,
    /// Per-line absolute floor; `None` means no floor.
    #[serde(default, alias = "minimumTransactionAmount")]
    pub minimum_transaction_amount: Option<Money>,
    /// Per-line absolute ceiling; `None` means no ceiling.
    #[serde(default, alias = "maximumTransactionAmount")]
    pub maximum_transaction_amount: Option<Money>,
    /// Which line sides this account accepts.
    #[serde(default, alias = "allowedPostingSides")]
    pub allowed_posting_sides: AccountPostingSides,
    #[serde(with = "crate::records::serde_timestamp")]
    pub created_at: Timestamp,
    #[serde(with = "crate::records::serde_timestamp")]
    pub updated_at: Timestamp,
}
