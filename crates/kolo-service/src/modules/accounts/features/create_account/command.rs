use kolo_core::{AccountPostingSides, AccountType, Money};
use serde::Deserialize;

/// Request to create a chart-of-accounts entry.
///
/// There is deliberately no organisation/tenant field. The organisation is
/// always taken from the authenticated `Principal` by the handler, never from
/// caller-supplied request data.
///
/// Field names stay snake_case for wire compatibility with the original
/// contract; the camelCase aliases accept the newer C# DTO spelling.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CreateAccountCommand {
    pub code: String,
    pub name: String,
    #[serde(alias = "accountType")]
    pub account_type: AccountType,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default, alias = "parentAccountId")]
    pub parent_account_id: Option<String>,
    #[serde(default, alias = "metadataJson")]
    pub metadata_json: Option<String>,
    #[serde(default, alias = "allowNegativeBalance")]
    pub allow_negative_balance: bool,
    #[serde(default, alias = "allowContraNormalPosting")]
    pub allow_contra_normal_posting: bool,
    #[serde(default, alias = "minimumBalance")]
    pub minimum_balance: Option<Money>,
    #[serde(default, alias = "maximumBalance")]
    pub maximum_balance: Option<Money>,
    #[serde(default, alias = "minimumTransactionAmount")]
    pub minimum_transaction_amount: Option<Money>,
    #[serde(default, alias = "maximumTransactionAmount")]
    pub maximum_transaction_amount: Option<Money>,
    #[serde(default, alias = "allowedPostingSides")]
    pub allowed_posting_sides: AccountPostingSides,
}

fn default_currency() -> String {
    crate::constants::DEFAULT_CURRENCY.to_owned()
}
