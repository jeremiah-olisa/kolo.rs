use super::*;
use crate::domain::ids::LedgerId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditFailure {
    pub sequence_number: i64,
    pub kind: AuditFailureKind,
    pub expected: Option<String>,
    pub actual: Option<String>,
    /// Entry that produced the failure, when the verifier has one. Additive:
    /// older reports simply omit the field on the wire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<LedgerId>,
    /// Chain band the failure belongs to. `None` is the legacy null band and
    /// is omitted from the wire for backwards compatibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organisation_id: Option<LedgerId>,
}
