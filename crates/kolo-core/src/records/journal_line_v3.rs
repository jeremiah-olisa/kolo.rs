use super::*;
use crate::domain::{ids::LedgerId, money::Money};
use serde::{Deserialize, Serialize};

/// One v3 journal line as it is stored and hashed by C#.
///
/// Both balances are mandatory: `BalanceBefore`/`BalanceAfter` are non-null
/// columns in the C# schema and already exposed by `JournalLineDetailDto`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct JournalLineV3 {
    #[serde(with = "serde_guid")]
    pub id: LedgerId,
    #[serde(with = "serde_guid")]
    pub account_id: LedgerId,
    pub amount: Money,
    pub is_debit: bool,
    pub currency: String,
    pub balance_before: Money,
    pub balance_after: Money,
    pub description: Option<String>,
    pub created_by_user_id: Option<String>,
    pub metadata_json: Option<String>,
    /// Present on rows read from the ledger; optional so the hash corpus stays
    /// unchanged (the preimage does not use account type).
    #[serde(default)]
    pub account_type: Option<AccountType>,
}
