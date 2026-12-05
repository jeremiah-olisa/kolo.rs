use super::*;
use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
use serde::{Deserialize, Serialize};

/// Storage-facing account row. `organisation_id` is never accepted from a
/// request DTO; the handler copies it from `ActionContext::principal`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub is_system: bool,
    #[serde(default)]
    pub parent_account_id: Option<LedgerId>,
    /// Derived hierarchy path (`/1000/1100/`). Server-computed; never accepted
    /// from a request DTO.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub metadata_json: Option<String>,
    #[serde(default)]
    pub allow_negative_balance: bool,
    #[serde(default)]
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
    pub created_at: Timestamp,
}
