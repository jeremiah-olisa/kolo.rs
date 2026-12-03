//! Period rollover and close job handler.

use std::sync::Arc;

use kolo_core::KoloError;
use kolo_jobs::{Job, JobHandler, JobKind};
use kolo_service::Ledger;
use serde_json::json;

pub struct PeriodJobHandler {
    kind: JobKind,
    ledger: Arc<Ledger>,
}

impl PeriodJobHandler {
    pub fn new(kind: JobKind, ledger: Arc<Ledger>) -> Self {
        Self { kind, ledger }
    }
}

#[async_trait::async_trait]
impl JobHandler for PeriodJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        match self.kind {
            JobKind::PeriodRollover => self.rollover(&job).await,
            JobKind::ClosePeriod => self.close(&job).await,
            _ => Err(KoloError::Config("not a period job".to_owned())),
        }
    }
}

impl PeriodJobHandler {
    async fn rollover(&self, job: &Job) -> Result<(), KoloError> {
        let months = job
            .payload
            .get("monthsAhead")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(12);
        self.ledger
            .call("periods.ensure_future", json!({ "monthsAhead": months }))
            .await?;
        Ok(())
    }

    async fn close(&self, job: &Job) -> Result<(), KoloError> {
        let year = required_i64(job, "year")?;
        let month = required_i64(job, "month")?;
        self.ledger
            .call(
                "closing.close_period",
                json!({ "year": year, "month": month }),
            )
            .await?;
        Ok(())
    }
}

fn required_i64(job: &Job, key: &str) -> Result<i64, KoloError> {
    job.payload
        .get(key)
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(|| KoloError::Validation(format!("job payload missing {key}")))
}
