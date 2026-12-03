use kolo_core::reads::BalanceMode;
use serde::Deserialize;

/// Read one account balance.
///
/// `mode` defaults to the new snapshot path (`snapshot`). Existing clients that
/// need the C# 0.3.1 behaviour explicitly send `"mode": "authoritative"`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GetBalanceCommand {
    #[serde(alias = "account_id")]
    pub account_id: String,
    #[serde(alias = "book_id")]
    pub book_id: Option<String>,
    #[serde(default)]
    pub mode: BalanceMode,
    #[serde(alias = "through_sequence")]
    pub through_sequence: Option<i64>,
}
