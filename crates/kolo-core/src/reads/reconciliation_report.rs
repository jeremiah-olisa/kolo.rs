use super::*;
use crate::domain::{ids::LedgerId, money::Money};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconciliationReport {
    #[serde(with = "crate::records::serde_guid")]
    pub source_book_id: LedgerId,
    #[serde(with = "crate::records::serde_guid")]
    pub target_book_id: LedgerId,
    pub differences: Vec<ReconciliationDifference>,
    pub total_difference: Money,
    pub is_balanced: bool,
}
