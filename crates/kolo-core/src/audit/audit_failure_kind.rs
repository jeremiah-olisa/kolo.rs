use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditFailureKind {
    SequenceGap,
    PreviousHashMismatch,
    MissingHash,
    MissingKey,
    HashMismatch,
    UnsupportedVersion,
    BalanceDrift,
}
