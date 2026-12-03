//! Response body for [`super::handler`]'s action.

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct EnsurePeriodResponse {
    pub year: i32,
    pub month: i32,
    pub locked: bool,
}
