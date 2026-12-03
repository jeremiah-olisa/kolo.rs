use crate::domain::{ids::LedgerId, time::Timestamp};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntryReferenceInfo {
    #[serde(with = "crate::records::serde_guid")]
    pub entry_id: LedgerId,
    pub reference: String,
    pub is_reversal: bool,
    pub is_reversed: bool,
    #[serde(with = "crate::records::serde_guid_opt")]
    pub reversed_by_entry_id: Option<LedgerId>,
    #[serde(with = "crate::records::serde_timestamp")]
    pub created_at: Timestamp,
}
