//! `audit.verify_snapshots` request.

use serde::Deserialize;

/// Optional filters for a read-only snapshot scan.
///
/// The tenant always comes from the principal; the body never carries one.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerifySnapshotsCommand {
    #[serde(default, alias = "book_id")]
    pub book_id: Option<String>,
    #[serde(default, alias = "account_id")]
    pub account_id: Option<String>,
    #[serde(default, alias = "through_sequence")]
    pub through_sequence: Option<i64>,
    #[serde(default, alias = "sample_size")]
    pub sample_size: Option<usize>,
}
