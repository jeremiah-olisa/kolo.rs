use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalPage<T> {
    pub items: Vec<T>,
    pub total_count: usize,
    pub page_size: usize,
    pub has_previous: bool,
    pub has_next: bool,
    pub next_reference: Option<String>,
    pub previous_reference: Option<String>,
}

impl<T> JournalPage<T> {
    pub fn empty(page_size: usize) -> Self {
        Self {
            items: Vec::new(),
            total_count: 0,
            page_size,
            has_previous: false,
            has_next: false,
            next_reference: None,
            previous_reference: None,
        }
    }
}
