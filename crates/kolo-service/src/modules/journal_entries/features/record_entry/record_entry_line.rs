//! One posting line inside a `journal.record_entry` request.

use serde::Deserialize;

/// One line in a posting request. Amounts are decimal strings, never JSON
/// numbers; balances are never supplied by the caller.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecordEntryLine {
    pub account_id: String,
    pub amount: String,
    pub entry_type: String,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default)]
    pub description: Option<String>,
}

fn default_currency() -> String {
    crate::constants::DEFAULT_CURRENCY.to_owned()
}
