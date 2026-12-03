//! Audit integrity job handler.

use std::sync::Arc;

use kolo_core::audit::AuditReport;
use kolo_core::KoloError;
use kolo_jobs::{Job, JobHandler, JobKind};
use kolo_service::Ledger;
use serde_json::json;

pub struct AuditJobHandler {
    kind: JobKind,
    ledger: Arc<Ledger>,
}

impl AuditJobHandler {
    pub fn new(kind: JobKind, ledger: Arc<Ledger>) -> Self {
        Self { kind, ledger }
    }
}

#[async_trait::async_trait]
impl JobHandler for AuditJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, _job: Job) -> Result<(), KoloError> {
        let operation = match self.kind {
            JobKind::IntegrityVerify => "audit.verify_integrity",
            JobKind::AuditChainVerify => "audit.verify_chain",
            _ => return Err(KoloError::Config("not an audit job".to_owned())),
        };
        let value = self.ledger.call(operation, json!({})).await?;
        let report: AuditReport = serde_json::from_value(value)?;
        if report.ok() {
            return Ok(());
        }
        Err(KoloError::Integrity(format!(
            "{operation} found {} failure(s) across {} entries",
            report.failures.len(),
            report.entries_checked
        )))
    }
}
