use std::collections::BTreeMap;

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
    "NGN".to_owned()
}

/// `journal.record_entry` request. The tenant always comes from `Principal`,
/// never from this DTO. `created_by_user_id` is accepted for v1 wire
/// compatibility but is replaced by the authenticated actor.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecordEntryCommand {
    pub book_id: String,
    pub reference: String,
    pub description: String,
    pub lines: Vec<RecordEntryLine>,
    #[serde(default)]
    pub entry_date: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub created_by_user_id: Option<String>,
    #[serde(default)]
    pub created_by_user_name: Option<String>,
    #[serde(default)]
    pub correlation_id: Option<String>,
    #[serde(default)]
    pub request_ip: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub metadata: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub approved_by_user_id: Option<String>,
    #[serde(default)]
    pub approved_at: Option<String>,
    #[serde(default)]
    pub key_id: Option<String>,
}
