//! Response body for [`super::handler`]'s action.

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct ValidateEntryResponse {
    pub valid: bool,
    pub lines: usize,
}
