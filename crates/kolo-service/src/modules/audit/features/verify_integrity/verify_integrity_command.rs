//! `audit.verify_integrity` request.

use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VerifyIntegrityCommand {
    #[serde(default)]
    pub organisation_id: Option<String>,
}
