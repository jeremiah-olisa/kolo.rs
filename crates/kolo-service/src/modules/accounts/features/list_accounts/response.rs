//! Response body for [`super::handler`]'s action.

use kolo_core::reads::AccountRow;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct ListAccountsResponse {
    pub accounts: Vec<AccountRow>,
}
