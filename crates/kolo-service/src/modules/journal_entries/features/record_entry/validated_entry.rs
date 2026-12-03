//! One fully validated journal entry request.

use kolo_core::{LedgerId, Timestamp};

use super::validated_line::ValidatedLine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedEntry {
    pub book_id: LedgerId,
    pub entry_date: Option<Timestamp>,
    pub approved_at: Option<Timestamp>,
    pub lines: Vec<ValidatedLine>,
}
