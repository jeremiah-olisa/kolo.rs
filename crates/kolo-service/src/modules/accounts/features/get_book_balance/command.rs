use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetBookBalanceQuery {
    #[serde(alias = "account_id")]
    pub account_id: String,
    #[serde(alias = "book_id")]
    pub book_id: String,
}
