use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryDetailQuery {
    #[serde(alias = "entry_id")]
    pub entry_id: String,
}
