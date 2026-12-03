use super::*;
use crate::{KoloError, MAX_PAGE_SIZE};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalPageRequest {
    pub filter: JournalFilter,
    #[serde(default)]
    pub sort: JournalSortField,
    #[serde(default)]
    pub direction: SortDirection,
    #[serde(default = "default_page_size")]
    pub page_size: usize,
    pub reference_cursor: Option<String>,
}

impl JournalPageRequest {
    pub fn capped_page_size(&self) -> usize {
        self.page_size.clamp(1, MAX_PAGE_SIZE)
    }

    pub fn cursor(&self) -> Result<Option<JournalCursor>, KoloError> {
        JournalCursor::decode(self.reference_cursor.as_deref())
    }
}
