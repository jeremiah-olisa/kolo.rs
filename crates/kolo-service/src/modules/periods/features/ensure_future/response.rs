//! `periods.ensure_future` response.

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnsureFuturePeriodsResponse {
    pub months: Vec<(i32, i32)>,
}
