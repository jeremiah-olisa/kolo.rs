//! Response body for [`super::handler`]'s action.

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct ExportCsvResponse {
    pub csv: String,
    pub row_count: u64,
    pub neutralised: bool,
}
