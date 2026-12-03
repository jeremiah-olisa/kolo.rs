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
    #[serde(default)]
    pub metadata_json: Option<String>,
    #[serde(default)]
    pub allow_negative_balance: bool,
    #[serde(default)]
    pub allow_contra_normal_posting: bool,
    #[serde(default)]
    pub minimum_balance: Option<Money>,
    pub created_at: Timestamp,
}
