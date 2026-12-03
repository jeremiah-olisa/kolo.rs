use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetAccountBalanceQuery {
    #[serde(alias = "account_id")]
    pub account_id: String,
    #[serde(default, alias = "book_id")]
    pub book_id: Option<String>,
}
