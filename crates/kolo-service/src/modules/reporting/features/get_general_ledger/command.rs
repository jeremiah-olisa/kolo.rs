use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralLedgerQuery {
    #[serde(alias = "account_id")]
    pub account_id: String,
    #[serde(default, alias = "book_id")]
    pub book_id: Option<String>,
    #[serde(default, alias = "from_sequence")]
    pub from_sequence: Option<i64>,
    #[serde(default, alias = "to_sequence")]
    pub to_sequence: Option<i64>,
}
