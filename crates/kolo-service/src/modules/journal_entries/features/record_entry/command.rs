//! `journal.record_entry` request DTO.

use std::collections::BTreeMap;

use serde::Deserialize;

pub use super::record_entry_line::RecordEntryLine;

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
    /// Mirrors the C# `ExecuteAsync(request, checkBalance, ct)` argument:
    /// default on, additive, and disableable to bypass only the
    /// debit-sufficiency guard.
    #[serde(default, alias = "check_balance")]
    pub check_balance: Option<bool>,
}
