//! Response body for [`super::handler`]'s action.

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct UpdateAccountResponse {
    pub updated: bool,
}
