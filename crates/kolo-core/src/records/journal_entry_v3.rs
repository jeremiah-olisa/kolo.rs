use super::*;
use crate::domain::{ids::LedgerId, time::Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One entry in the shape required by the exact C# `BuildV3Preimage`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct JournalEntryV3 {
    /// Present for persisted rows; absent in hash-corpus payloads.
    #[serde(default, with = "serde_guid_opt")]
    pub id: Option<LedgerId>,
    /// Stored digest for persisted rows; absent in hash-corpus payloads and
    /// never part of the preimage.
    #[serde(default)]
    pub hash: Option<String>,
    pub sequence_number: i64,
    pub reference: String,
    pub description: String,
    pub previous_hash: String,
    pub source: String,
    /// Persisted flag; the v3 preimage does not include it.
    #[serde(default)]
    pub is_reversal: bool,
    pub signature_version: String,
    #[serde(with = "serde_guid_opt")]
    pub organisation_id: Option<LedgerId>,
    #[serde(with = "serde_guid")]
    pub book_id: LedgerId,
    pub key_id: Option<String>,
    pub created_by_user_id: String,
    pub created_by_user_name: Option<String>,
    pub approved_by_user_id: Option<String>,
    #[serde(with = "serde_timestamp_opt")]
    pub approved_at: Option<Timestamp>,
    #[serde(with = "serde_guid_opt")]
    pub reversed_entry_id: Option<LedgerId>,
    pub reversal_reason: Option<String>,
    pub correlation_id: Option<String>,
    pub request_ip: Option<String>,
    pub user_agent: Option<String>,
    #[serde(with = "serde_timestamp")]
    pub entry_date: Timestamp,
    #[serde(with = "serde_timestamp")]
    pub created_at: Timestamp,
    pub lines: Vec<JournalLineV3>,
    /// `None` and `Some(empty map)` both render as `""` in the v3 preimage.
    pub metadata: Option<BTreeMap<String, String>>,
}
