//! `closing.close_period` response.

use kolo_core::records::JournalEntryV3;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClosePeriodResponse {
    pub year: i32,
    pub month: i32,
    pub locked: bool,
    pub entries: Vec<JournalEntryV3>,
}
