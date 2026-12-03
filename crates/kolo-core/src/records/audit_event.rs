use crate::domain::{ids::LedgerId, time::Timestamp};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditEvent {
    pub actor_id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub operation: String,
    pub outcome: String,
    pub at: Timestamp,
}
