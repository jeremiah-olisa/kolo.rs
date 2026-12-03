use crate::domain::{ids::LedgerId, money::Money};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconciliationDifference {
    #[serde(with = "crate::records::serde_guid")]
    pub account_id: LedgerId,
    pub source_amount: Money,
    pub target_amount: Money,
    pub difference: Money,
}
