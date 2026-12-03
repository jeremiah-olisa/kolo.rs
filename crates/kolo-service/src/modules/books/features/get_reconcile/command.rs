use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconcileBooksQuery {
    #[serde(alias = "source_book_id")]
    pub source_book_id: String,
    #[serde(alias = "target_book_id")]
    pub target_book_id: String,
}
