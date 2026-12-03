use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditFailure {
    pub sequence_number: i64,
    pub kind: AuditFailureKind,
    pub expected: Option<String>,
    pub actual: Option<String>,
}
