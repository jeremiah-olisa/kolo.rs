use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialBalanceQuery {
    #[serde(default, alias = "book_id")]
    pub book_id: Option<String>,
}
