use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAccountsQuery {
    /// JSON object the account metadata must contain.
    #[serde(default, alias = "metadata_filter")]
    pub metadata_filter: Option<String>,
}
