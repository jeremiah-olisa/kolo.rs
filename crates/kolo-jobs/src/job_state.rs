//! Lifecycle states of a persisted job.

use kolo_core::KoloError;
use serde::{Deserialize, Serialize};

/// Lifecycle of a durable job. `Leased` is still retryable after the lease
/// expires; `Completed` and `DeadLetter` are terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Pending,
    Leased,
    Completed,
    DeadLetter,
}

impl JobState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Leased => "leased",
            Self::Completed => "completed",
            Self::DeadLetter => "dead_letter",
        }
    }

    pub fn parse(value: &str) -> Result<Self, KoloError> {
        match value {
            "pending" => Ok(Self::Pending),
            "leased" => Ok(Self::Leased),
            "completed" => Ok(Self::Completed),
            "dead_letter" => Ok(Self::DeadLetter),
            other => Err(KoloError::Validation(format!(
                "unknown job state {other:?}"
            ))),
        }
    }
}
