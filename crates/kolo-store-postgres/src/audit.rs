//! Load persisted entries and run the pure audit verifiers.

use async_trait::async_trait;
use kolo_core::audit::{verify_chain, verify_integrity_with, AuditReport};
use kolo_core::ports::{HashKeyProvider, LedgerAuditStore};
use kolo_core::records::JournalEntryV3;
use kolo_core::{KoloError, LedgerId};
use sqlx::QueryBuilder;

use crate::reads::entry_from_row;
use crate::PostgresStore;

#[async_trait]
impl LedgerAuditStore for PostgresStore {
    async fn audit_chain(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<AuditReport, KoloError> {
        let entries = self.load_entries(organisation_id).await?;
        Ok(verify_chain(&entries))
    }

    async fn audit_integrity(
        &self,
        organisation_id: Option<LedgerId>,
        keys: &dyn HashKeyProvider,
    ) -> Result<AuditReport, KoloError> {
        let entries = self.load_entries(organisation_id).await?;
        Ok(verify_integrity_with(&entries, |key_id| {
            keys.resolve(key_id).map(|(_, key)| key)
        }))
    }

    async fn audit_access_chain(
        &self,
        organisation_id: Option<LedgerId>,
        key: &[u8],
    ) -> Result<AuditReport, KoloError> {
        PostgresStore::audit_access_chain(self, organisation_id, key).await
    }
}

impl PostgresStore {
    async fn load_entries(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<Vec<JournalEntryV3>, KoloError> {
        let mut builder = QueryBuilder::<sqlx::Postgres>::new(self.entry_select());
        builder
            .push(" AND e.\"OrganisationId\" IS NOT DISTINCT FROM ")
            .push_bind(organisation_id.map(|id| id.to_string()))
            .push("::uuid ORDER BY e.\"SequenceNumber\" ASC");
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let rows = crate::rls_exec!(self, tx, builder.build(), fetch_all)
            .map_err(|error| KoloError::Store(format!("audit load entries: {error}")))?;

        let ids: Vec<String> = rows
            .iter()
            .map(|row| sqlx::Row::get::<String, _>(row, 0))
            .collect();
        let mut lines = self.lines_by_entry_scoped(tx.as_mut(), &ids).await?;
        self.commit_if_rls(tx).await?;
        rows.iter()
            .map(|row| {
                let id: String = sqlx::Row::get(row, 0);
                entry_from_row(row, lines.remove(&id).unwrap_or_default())
            })
            .collect()
    }
}
