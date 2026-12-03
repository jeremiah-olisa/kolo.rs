use super::*;
use crate::domain::ids::LedgerId;
use serde::{Deserialize, Serialize};

/// Result of a read-only balance audit.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BalanceRecomputeReport {
    /// Not derivable from lines alone; callers with tenant context may fill it.
    #[serde(with = "serde_guid_opt")]
    pub tenant: Option<LedgerId>,
    pub lines_checked: usize,
    pub drift: Vec<BalanceDrift>,
}
