//! Validated payload for snapshot rebuild/verify jobs.

use kolo_core::{KoloError, LedgerId};
use kolo_jobs::Job;
use serde_json::Value;

/// The account and sequence a snapshot job targets.
pub struct SnapshotPayload {
    pub book_id: LedgerId,
    pub account_id: LedgerId,
    pub through_sequence: i64,
}

impl SnapshotPayload {
    pub fn parse(job: &Job) -> Result<Self, KoloError> {
        let value: Value = job.payload.clone();
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| KoloError::Validation(format!("job payload missing {key}")))
        };
        Ok(Self {
            book_id: LedgerId::parse_dotnet_str(text("bookId")?)
                .map_err(|_| KoloError::Validation("job bookId is not a GUID".to_owned()))?,
            account_id: LedgerId::parse_dotnet_str(text("accountId")?)
                .map_err(|_| KoloError::Validation("job accountId is not a GUID".to_owned()))?,
            through_sequence: value
                .get("throughSequence")
                .and_then(Value::as_i64)
                .ok_or_else(|| {
                    KoloError::Validation("job payload missing throughSequence".to_owned())
                })?,
        })
    }
}
