//! `audit.verify_chain` request.

use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VerifyChainCommand {
    #[serde(default)]
    pub organisation_id: Option<String>,
}
