use super::*;
use crate::audit::AuditReport;
use crate::domain::ids::LedgerId;
use crate::KoloError;
use async_trait::async_trait;

#[async_trait]
pub trait LedgerAuditStore: Send + Sync {
    async fn audit_chain(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<AuditReport, KoloError>;

    async fn audit_integrity(
        &self,
        organisation_id: Option<LedgerId>,
        keys: &dyn HashKeyProvider,
    ) -> Result<AuditReport, KoloError>;

    async fn audit_access_chain(
        &self,
        _organisation_id: Option<LedgerId>,
        _key: &[u8],
    ) -> Result<AuditReport, KoloError> {
        Ok(AuditReport::default())
    }
}
