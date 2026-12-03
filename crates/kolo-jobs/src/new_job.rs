//! The request shape accepted by a queue's enqueue operation.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::JobKind;

/// Input to [`crate::JobQueue::enqueue`]. The queue assigns `id`, `attempts`,
/// state and the initial lease.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewJob {
    pub kind: JobKind,
    pub tenant: Option<String>,
    pub payload: Value,
    pub idempotency_key: String,
    pub max_attempts: u16,
    pub run_after: i64,
}

impl NewJob {
    /// Create a job that is due immediately with the default retry budget.
    pub fn new(kind: JobKind, idempotency_key: impl Into<String>) -> Self {
        Self {
            kind,
            tenant: None,
            payload: Value::Null,
            idempotency_key: idempotency_key.into(),
            max_attempts: 5,
            run_after: 0,
        }
    }

    pub fn with_tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }

    pub fn with_payload(mut self, payload: Value) -> Self {
        self.payload = payload;
        self
    }

    pub fn with_max_attempts(mut self, max_attempts: u16) -> Self {
        self.max_attempts = max_attempts;
        self
    }

    pub fn run_after(mut self, run_after: i64) -> Self {
        self.run_after = run_after;
        self
    }
}
