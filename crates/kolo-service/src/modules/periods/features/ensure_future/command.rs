//! `periods.ensure_future` request.

use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnsureFuturePeriodsCommand {
    #[serde(default)]
    pub months_ahead: Option<u32>,
}
