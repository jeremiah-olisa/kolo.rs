use kolo_core::reads::BalanceMode;
use serde::Deserialize;

/// Read one account balance.
///
/// `mode` defaults to the new snapshot path (`snapshot`). Existing clients that
/// need the C# 0.3.1 behaviour explicitly send `"mode": "authoritative"`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct GetBalanceCommand {
    pub account_id: String,
    pub book_id: Option<String>,
    #[serde(default)]
    pub mode: BalanceMode,
    pub through_sequence: Option<i64>,
}
