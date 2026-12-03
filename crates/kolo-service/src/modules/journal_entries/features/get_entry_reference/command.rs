use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
pub struct EntryReferenceQuery {
    pub reference: String,
}
