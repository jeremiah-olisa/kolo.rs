use kolo_core::AccountPostingSides;
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountCommand {
    #[serde(alias = "account_id")]
    pub account_id: String,
    pub name: Option<String>,
    /// Optional replacement code. Changing it recomputes this account's and
    /// its descendants' derived paths.
    #[serde(default)]
    pub code: Option<String>,
    /// Optional replacement parent account. The server rejects a cycle and
    /// recomputes the moved subtree's paths.
    #[serde(default, alias = "parentAccountId", alias = "parent_account_id")]
    pub parent_account_id: Option<String>,
    #[serde(default, alias = "metadata_json")]
    pub metadata_json: Option<String>,
    #[serde(default, alias = "allow_negative_balance")]
    pub allow_negative_balance: Option<bool>,
    #[serde(default, alias = "allow_contra_normal_posting")]
    pub allow_contra_normal_posting: Option<bool>,
    #[serde(default, alias = "minimum_balance")]
    pub minimum_balance: Option<String>,
    #[serde(default, alias = "maximum_balance")]
    pub maximum_balance: Option<String>,
    #[serde(default, alias = "minimum_transaction_amount")]
    pub minimum_transaction_amount: Option<String>,
    #[serde(default, alias = "maximum_transaction_amount")]
    pub maximum_transaction_amount: Option<String>,
    #[serde(default, alias = "allowed_posting_sides")]
    pub allowed_posting_sides: Option<AccountPostingSides>,
    /// Explicitly removes the floor. Needed because `minimumBalance: null`
    /// cannot be distinguished from an omitted field.
    #[serde(default, alias = "clear_minimum_balance")]
    pub clear_minimum_balance: bool,
    #[serde(default, alias = "clear_maximum_balance")]
    pub clear_maximum_balance: bool,
    #[serde(default, alias = "clear_minimum_transaction_amount")]
    pub clear_minimum_transaction_amount: bool,
    #[serde(default, alias = "clear_maximum_transaction_amount")]
    pub clear_maximum_transaction_amount: bool,
}
