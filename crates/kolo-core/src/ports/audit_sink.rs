use crate::records::AuditEvent;
use crate::KoloError;
use async_trait::async_trait;

/// Access/audit sink. `access_log=false` makes this a no-op at the
/// `ActionContext` boundary, not at each handler.
#[async_trait]
pub trait AuditSink: Send + Sync {
    async fn record(&self, event: AuditEvent) -> Result<(), KoloError>;
}
