use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialBalanceQuery {
    #[serde(default, alias = "book_id")]
    pub book_id: Option<String>,
    /// Accounting year. When both year and month are supplied the report covers
    /// that UTC month; omitting them keeps the all-time behaviour.
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub month: Option<u32>,
}
