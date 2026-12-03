//! A persisted job row.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{JobKind, JobState};

/// A persisted job. `tenant` is nullable because single-tenant deployments do
/// not have an organisation scope; when present it is the organisation id and
/// must match the tenant the handler's action runs under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub kind: JobKind,
    pub tenant: Option<String>,
    pub payload: Value,
    pub idempotency_key: String,
    pub attempts: u16,
    pub max_attempts: u16,
    pub run_after: i64,
    pub lease_until: i64,
    pub state: JobState,
}
