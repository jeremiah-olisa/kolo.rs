use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountCommand {
    #[serde(alias = "account_id")]
    pub account_id: String,
    pub name: Option<String>,
    #[serde(default, alias = "metadata_json")]
    pub metadata_json: Option<String>,
    #[serde(default, alias = "allow_negative_balance")]
    pub allow_negative_balance: Option<bool>,
    #[serde(default, alias = "allow_contra_normal_posting")]
    pub allow_contra_normal_posting: Option<bool>,
    #[serde(default, alias = "minimum_balance")]
    pub minimum_balance: Option<String>,
    /// Explicitly removes the floor. Needed because `minimumBalance: null`
    /// cannot be distinguished from an omitted field.
    #[serde(default)]
    pub clear_minimum_balance: bool,
}
