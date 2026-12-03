//! Response body for [`super::handler`]'s action.

use kolo_core::reads::TrialBalanceRow;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct TrialBalanceResponse {
    pub accounts: Vec<TrialBalanceRow>,
}
