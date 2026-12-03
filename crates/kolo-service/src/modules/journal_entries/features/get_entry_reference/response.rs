//! Response body for [`super::handler`]'s action.

use kolo_core::reads::JournalEntryReferenceInfo;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct EntryReferenceResponse {
    pub entry: Option<JournalEntryReferenceInfo>,
}
