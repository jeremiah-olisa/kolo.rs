//! Snapshot rebuild and verify job handler.

use std::sync::Arc;

use kolo_core::{KoloError, LedgerId};
use kolo_jobs::{Job, JobHandler, JobKind};
use kolo_store_postgres::PostgresStore;

use super::snapshot_payload::SnapshotPayload;

pub struct SnapshotJobHandler {
    kind: JobKind,
    store: Arc<PostgresStore>,
}

impl SnapshotJobHandler {
    pub fn new(kind: JobKind, store: Arc<PostgresStore>) -> Self {
        Self { kind, store }
    }
}

#[async_trait::async_trait]
impl JobHandler for SnapshotJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        let payload = SnapshotPayload::parse(&job)?;
        let organisation_id = parse_tenant(job.tenant.as_deref())?;
        match self.kind {
            JobKind::SnapshotRebuild => self.rebuild(organisation_id, &payload).await,
            JobKind::SnapshotVerify => self.verify(organisation_id, &payload).await,
            _ => Err(KoloError::Config("not a snapshot job".to_owned())),
        }
    }
}

impl SnapshotJobHandler {
    async fn rebuild(
        &self,
        organisation_id: Option<LedgerId>,
        payload: &SnapshotPayload,
    ) -> Result<(), KoloError> {
        self.store
            .build_balance_snapshot(
                organisation_id,
                payload.book_id,
                payload.account_id,
                payload.through_sequence,
            )
            .await?;
        Ok(())
    }

    async fn verify(
        &self,
        organisation_id: Option<LedgerId>,
        payload: &SnapshotPayload,
    ) -> Result<(), KoloError> {
        let ok = self
            .store
            .verify_balance_snapshot(
                organisation_id,
                payload.book_id,
                payload.account_id,
                payload.through_sequence,
            )
            .await?;
        if ok {
            return Ok(());
        }
        Err(KoloError::Integrity(format!(
            "snapshot drift for account {} at sequence {}",
            payload.account_id, payload.through_sequence
        )))
    }
}

fn parse_tenant(value: Option<&str>) -> Result<Option<LedgerId>, KoloError> {
    value
        .map(|tenant| {
            LedgerId::parse_dotnet_str(tenant)
                .map_err(|_| KoloError::Validation("job tenant is not a GUID".to_owned()))
        })
        .transpose()
}
