use super::*;
use crate::records::AuditEvent;
use crate::KoloError;
use async_trait::async_trait;

#[derive(Clone, Copy, Debug, Default)]
pub struct NoopAuditSink;

#[async_trait]
impl AuditSink for NoopAuditSink {
    async fn record(&self, _event: AuditEvent) -> Result<(), KoloError> {
        Ok(())
    }
}
