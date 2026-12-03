//! `closing.close_period` request.

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosePeriodCommand {
    pub year: i32,
    pub month: i32,
    /// Book to close. C# `IClosePeriodCommand` closes one book at a time.
    #[serde(default, alias = "book_id")]
    pub book_id: Option<String>,
}
