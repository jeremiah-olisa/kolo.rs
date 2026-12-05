//! Load persisted entries and run the pure audit verifiers.

use async_trait::async_trait;
use kolo_core::audit::{
    verify_chain, verify_chain_bands, verify_integrity_bands, verify_integrity_with, AuditBand,
    AuditReport,
};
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
        match organisation_id {
            Some(organisation_id) => {
                let entries = self.load_entries(Some(organisation_id)).await?;
                Ok(verify_chain(&entries))
            }
            None => {
                let bands = PostgresStore::load_all_bands(self, 0).await?;
                Ok(verify_chain_bands(&bands))
            }
        }
    }

    async fn audit_integrity(
        &self,
        organisation_id: Option<LedgerId>,
        keys: &dyn HashKeyProvider,
    ) -> Result<AuditReport, KoloError> {
        let resolve = |key_id: Option<&str>| keys.resolve(key_id).map(|(_, key)| key);
        match organisation_id {
            Some(organisation_id) => {
                let entries = self.load_entries(Some(organisation_id)).await?;
                Ok(verify_integrity_with(&entries, resolve))
            }
            None => {
                let bands = PostgresStore::load_all_bands(self, 0).await?;
                Ok(verify_integrity_bands(&bands, resolve))
            }
        }
    }

    async fn audit_access_chain(
        &self,
        organisation_id: Option<LedgerId>,
        key: &[u8],
    ) -> Result<AuditReport, KoloError> {
        PostgresStore::audit_access_chain(self, organisation_id, key).await
    }

    async fn load_all_bands(&self, limit: usize) -> Result<Vec<AuditBand>, KoloError> {
        PostgresStore::load_all_bands(self, limit).await
    }
}

impl PostgresStore {
    /// One band per organisation plus the legacy null band, ordered null-first
    /// and then by organisation id so reports are deterministic.
    pub async fn load_all_bands(&self, limit: usize) -> Result<Vec<AuditBand>, KoloError> {
        let organisations = self.journal_organisations().await?;
        let mut bands = Vec::with_capacity(organisations.len());
        for organisation_id in organisations {
            let entries = self.load_entries_bounded(organisation_id, limit).await?;
            bands.push(AuditBand {
                organisation_id,
                entries,
            });
        }
        Ok(bands)
    }

    async fn load_entries(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<Vec<JournalEntryV3>, KoloError> {
        self.load_entries_bounded(organisation_id, 0).await
    }

    async fn load_entries_bounded(
        &self,
        organisation_id: Option<LedgerId>,
        limit: usize,
    ) -> Result<Vec<JournalEntryV3>, KoloError> {
        let mut builder = QueryBuilder::<sqlx::Postgres>::new(self.entry_select());
        builder
            .push(" AND e.\"OrganisationId\" IS NOT DISTINCT FROM ")
            .push_bind(organisation_id.map(|id| id.to_string()))
            .push("::uuid ORDER BY e.\"SequenceNumber\" ASC");
        if limit > 0 {
            builder.push(" LIMIT ").push_bind(limit as i64);
        }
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

    /// Distinct journal organisations, legacy null band first.
    async fn journal_organisations(&self) -> Result<Vec<Option<LedgerId>>, KoloError> {
        let mut tx = self.tenant_tx_if_rls(None).await?;
        let rows: Vec<Option<String>> = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar(&format!(
                r#"SELECT DISTINCT "OrganisationId"::text
                   FROM {schema}."JournalEntries""#,
                schema = self.schema
            )),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("audit bands: {error}")))?;
        self.commit_if_rls(tx).await?;

        let mut organisations = rows
            .into_iter()
            .map(|value| match value {
                Some(raw) => LedgerId::parse_dotnet_str(&raw)
                    .map(Some)
                    .map_err(KoloError::Store),
                None => Ok(None),
            })
            .collect::<Result<Vec<_>, _>>()?;
        organisations.sort();
        Ok(organisations)
    }
}
