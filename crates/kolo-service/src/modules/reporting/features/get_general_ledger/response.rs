//! Response body for [`super::handler`]'s action.

use kolo_core::reads::GeneralLedgerRow;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct GeneralLedgerResponse {
    pub lines: Vec<GeneralLedgerRow>,
}
