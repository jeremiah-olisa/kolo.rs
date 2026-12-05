//! FinanceAuditEntries append + verification.

use kolo_core::audit::{AuditFailure, AuditFailureKind, AuditReport, ChainBandReport};
use kolo_core::hash::compute_audit_hex;
use kolo_core::records::AuditEvent;
use kolo_core::{KoloError, LedgerId};
use sqlx::Row;
use uuid::Uuid;

use crate::constants::{AUDIT_CHAIN_VERSION, AUDIT_GENESIS_HASH};
use crate::PostgresStore;

impl PostgresStore {
    /// Append one audit row, chaining from the tenant's current audit tail.
    pub async fn append_audit(&self, event: &AuditEvent, key: &[u8]) -> Result<(), KoloError> {
        let mut tx = self.tenant_tx_if_rls(event.organisation_id).await?;
        let organisation = event.organisation_id.map(|id| id.to_string());
        let sequence_number: i64 = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar::<_, i64>(&format!(
                r#"SELECT COALESCE(MAX("SequenceNumber"), 0)::bigint
                   FROM {schema}."FinanceAuditEntries"
                   WHERE "OrganisationId" IS NOT DISTINCT FROM $1::uuid"#,
                schema = self.schema
            ))
            .bind(organisation.clone()),
            fetch_one
        )
        .map_err(|error| KoloError::Store(format!("audit sequence: {error}")))?
            + 1;
        let previous: Option<String> = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar::<_, String>(&format!(
                r#"SELECT "Hash" FROM {schema}."FinanceAuditEntries"
                   WHERE "OrganisationId" IS NOT DISTINCT FROM $1::uuid
                   ORDER BY ("SequenceNumber" IS NULL) ASC,
                            "SequenceNumber" DESC NULLS LAST,
                            "ChangedAt" DESC, "Id" DESC LIMIT 1"#,
                schema = self.schema
            ))
            .bind(organisation.clone()),
            fetch_optional
        )
        .map_err(|error| KoloError::Store(format!("audit tail: {error}")))?;
        let previous = previous.unwrap_or_else(|| AUDIT_GENESIS_HASH.to_owned());
        let preimage = format!(
            "{AUDIT_CHAIN_VERSION}|{table}|{operation}|{record}|{by}|{ip}|{description}|{before}|{after}|{previous}",
            table = "Kolo",
            operation = event.operation,
            record = event.actor_id,
            by = event.actor_id,
            ip = "",
            description = event.outcome,
            before = "",
            after = "",
        );
        let hash = compute_audit_hex(&preimage, key);
        let sql = format!(
            r#"INSERT INTO {schema}."FinanceAuditEntries"
               ("Id","TableName","OperationType","RecordId","ChangedBy","ChangedAt",
                "Description","Hash","PreviousAuditEntryHash","OrganisationId","SequenceNumber")
               VALUES ($1::uuid,$2,$3,$4,$5,$6::timestamptz,$7,$8,$9,$10::uuid,$11::bigint)"#,
            schema = self.schema
        );
        crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(Uuid::now_v7().to_string())
                .bind("Kolo")
                .bind(&event.operation)
                .bind(event.actor_id.to_string())
                .bind(event.actor_id.to_string())
                .bind(event.at.format_dotnet_o())
                .bind(&event.outcome)
                .bind(&hash)
                .bind(&previous)
                .bind(organisation)
                .bind(sequence_number),
            execute
        )
        .map_err(|error| KoloError::Store(format!("append_audit: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(())
    }
}

impl PostgresStore {
    /// Verify one band when an organisation is supplied, or every band plus
    /// the legacy null band when it is not. The global form matches the C#
    /// `VerifyAuditChainCommand`, which verifies every band in one report.
    pub async fn audit_access_chain(
        &self,
        organisation_id: Option<LedgerId>,
        key: &[u8],
    ) -> Result<AuditReport, KoloError> {
        match organisation_id {
            Some(organisation_id) => {
                let rows = self.load_audit_rows(Some(organisation_id), 0).await?;
                let band = verify_access_band(Some(organisation_id), &rows, key);
                Ok(single_band_report(band))
            }
            None => self.audit_access_chain_all(key, 0).await,
        }
    }

    /// Verify every access-audit band independently. A tampered row in one
    /// band cannot mark another band invalid.
    pub async fn audit_access_chain_all(
        &self,
        key: &[u8],
        limit: usize,
    ) -> Result<AuditReport, KoloError> {
        let organisations = self.audit_organisations().await?;
        let mut bands = Vec::with_capacity(organisations.len());
        for organisation_id in organisations {
            let rows = self.load_audit_rows(organisation_id, limit).await?;
            bands.push(verify_access_band(organisation_id, &rows, key));
        }
        Ok(AuditReport::combine_bands(bands, 0))
    }

    /// Distinct audit organisations, legacy null band first.
    async fn audit_organisations(&self) -> Result<Vec<Option<LedgerId>>, KoloError> {
        let mut tx = self.tenant_tx_if_rls(None).await?;
        let rows: Vec<Option<String>> = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar(&format!(
                r#"SELECT DISTINCT "OrganisationId"::text
                   FROM {schema}."FinanceAuditEntries""#,
                schema = self.schema
            )),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("audit_access_chain bands: {error}")))?;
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

    async fn load_audit_rows(
        &self,
        organisation_id: Option<LedgerId>,
        limit: usize,
    ) -> Result<Vec<AccessAuditRow>, KoloError> {
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let mut sql = format!(
            r#"SELECT "Id"::text,"TableName","OperationType","RecordId","ChangedBy","ChangedByIp",
                      "Description","BeforeSnapshot"::text,"AfterSnapshot"::text,
                      "Hash","PreviousAuditEntryHash","ChangedAt","SequenceNumber"
               FROM {schema}."FinanceAuditEntries"
               WHERE "OrganisationId" IS NOT DISTINCT FROM $1::uuid
               ORDER BY ("SequenceNumber" IS NOT NULL) ASC,
                        "SequenceNumber" ASC NULLS FIRST,
                        "ChangedAt" ASC, "Id" ASC"#,
            schema = self.schema
        );
        if limit > 0 {
            sql.push_str(" LIMIT $2");
        }
        let query = sqlx::query(sql.as_str()).bind(organisation_id.map(|id| id.to_string()));
        let query = if limit > 0 {
            query.bind(limit as i64)
        } else {
            query
        };
        let rows = crate::rls_exec!(self, tx, query, fetch_all)
            .map_err(|error| KoloError::Store(format!("audit_access_chain: {error}")))?;
        self.commit_if_rls(tx).await?;
        rows.iter().map(AccessAuditRow::from_row).collect()
    }
}

/// One row of the access-audit trail, shaped for the pure verifier.
struct AccessAuditRow {
    id: LedgerId,
    table_name: String,
    operation_type: String,
    record_id: String,
    changed_by: String,
    changed_by_ip: Option<String>,
    description: Option<String>,
    before_snapshot: Option<String>,
    after_snapshot: Option<String>,
    hash: String,
    previous_hash: String,
    sequence: Option<i64>,
}

impl AccessAuditRow {
    fn from_row(row: &sqlx::postgres::PgRow) -> Result<Self, KoloError> {
        let id: String = row.get("Id");
        Ok(Self {
            id: LedgerId::parse_dotnet_str(&id).map_err(KoloError::Store)?,
            table_name: row.get("TableName"),
            operation_type: row.get("OperationType"),
            record_id: row.get("RecordId"),
            changed_by: row.get("ChangedBy"),
            changed_by_ip: row.get("ChangedByIp"),
            description: row.get("Description"),
            before_snapshot: row.get("BeforeSnapshot"),
            after_snapshot: row.get("AfterSnapshot"),
            hash: row.get("Hash"),
            previous_hash: row.get("PreviousAuditEntryHash"),
            sequence: row.get("SequenceNumber"),
        })
    }
}

/// Verify one band: sequence continuity, linkage and (for sequenced rows) the
/// recomputed `audit-v2` content hash. Legacy rows carry an unreproducible
/// pre-0.2.0 hash, so only their linkage is checked.
fn verify_access_band(
    organisation_id: Option<LedgerId>,
    rows: &[AccessAuditRow],
    key: &[u8],
) -> ChainBandReport {
    let mut failures = Vec::new();
    let mut previous = AUDIT_GENESIS_HASH.to_owned();
    let mut expected_sequence = 1i64;

    for (index, row) in rows.iter().enumerate() {
        let ordinal = row.sequence.unwrap_or(index as i64 + 1);
        if row.previous_hash != previous {
            failures.push(access_failure(
                row,
                ordinal,
                organisation_id,
                AuditFailureKind::PreviousHashMismatch,
                Some(previous.clone()),
                Some(row.previous_hash.clone()),
            ));
        }
        if let Some(sequence) = row.sequence {
            if sequence != expected_sequence {
                failures.push(access_failure(
                    row,
                    sequence,
                    organisation_id,
                    AuditFailureKind::SequenceGap,
                    Some(expected_sequence.to_string()),
                    Some(sequence.to_string()),
                ));
            }
            let expected = compute_audit_hex(&access_preimage(row, &previous), key);
            if !expected.eq_ignore_ascii_case(&row.hash) {
                failures.push(access_failure(
                    row,
                    sequence,
                    organisation_id,
                    AuditFailureKind::HashMismatch,
                    Some(expected),
                    Some(row.hash.clone()),
                ));
            }
            expected_sequence = sequence + 1;
        }
        previous = row.hash.clone();
    }

    ChainBandReport {
        organisation_id,
        entries: rows.len(),
        valid: failures.is_empty(),
        failures,
        first_sequence: rows.first().and_then(|row| row.sequence).unwrap_or(0),
        last_sequence: rows.last().and_then(|row| row.sequence).unwrap_or(0),
    }
}

fn access_preimage(row: &AccessAuditRow, previous: &str) -> String {
    format!(
        "{AUDIT_CHAIN_VERSION}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        row.table_name,
        row.operation_type,
        row.record_id,
        row.changed_by,
        row.changed_by_ip.clone().unwrap_or_default(),
        row.description.clone().unwrap_or_default(),
        row.before_snapshot.clone().unwrap_or_default(),
        row.after_snapshot.clone().unwrap_or_default(),
        previous,
    )
}

fn access_failure(
    row: &AccessAuditRow,
    sequence_number: i64,
    organisation_id: Option<LedgerId>,
    kind: AuditFailureKind,
    expected: Option<String>,
    actual: Option<String>,
) -> AuditFailure {
    AuditFailure {
        sequence_number,
        kind,
        expected,
        actual,
        entry_id: Some(row.id),
        organisation_id,
    }
}

fn single_band_report(band: ChainBandReport) -> AuditReport {
    AuditReport {
        entries_checked: band.entries,
        lines_checked: 0,
        failures: band.failures.clone(),
        bands: vec![band],
    }
}
