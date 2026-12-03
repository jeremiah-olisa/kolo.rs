//! One resolved journal line held by the v2 builder.

use super::post_entry_type::PostEntryType;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PostLine {
    pub(crate) account_id: String,
    pub(crate) amount: String,
    pub(crate) entry_type: PostEntryType,
    pub(crate) currency: String,
    pub(crate) description: Option<String>,
}
