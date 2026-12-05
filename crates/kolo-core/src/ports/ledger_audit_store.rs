use super::*;
use crate::audit::{AuditBand, AuditReport};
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

    /// Load one journal band per organisation plus the legacy null band, so a
    /// verifier can report per-band results without cross-band contamination.
    ///
    /// `limit` caps the number of entries per band (`0` means unlimited).
    ///
    /// The default fails closed: a store that never implements multi-band
    /// loading must not silently report an empty or partial ledger.
    async fn load_all_bands(&self, _limit: usize) -> Result<Vec<AuditBand>, KoloError> {
        Err(KoloError::Config(
            "ledger audit store does not support multi-band verification".to_owned(),
        ))
    }
}
