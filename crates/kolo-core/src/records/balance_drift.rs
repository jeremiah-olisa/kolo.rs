use super::*;
use crate::domain::{ids::LedgerId, money::Money};
use serde::{Deserialize, Serialize};

/// One observed balance mismatch. Never applied as a repair.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BalanceDrift {
    #[serde(with = "serde_guid")]
    pub account_id: LedgerId,
    /// 1-based position of the line in the supplied sequence order.
    pub sequence_number: i64,
    #[serde(with = "serde_guid")]
    pub line_id: LedgerId,
    pub stored_before: Money,
    pub computed_before: Money,
    pub stored_after: Money,
    pub computed_after: Money,
}
