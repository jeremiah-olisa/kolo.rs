use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReverseEntryCommand {
    #[serde(alias = "entry_id")]
    pub entry_id: String,
    pub reason: String,
}
