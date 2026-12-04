//! FinanceAuditEntries append + verification.

use kolo_core::audit::{AuditFailure, AuditFailureKind, AuditReport};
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
        let previous: Option<String> = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar(&format!(
                r#"SELECT "Hash" FROM {schema}."FinanceAuditEntries"
                   WHERE "OrganisationId" IS NOT DISTINCT FROM $1::uuid
                   ORDER BY "ChangedAt" DESC, "Id" DESC LIMIT 1"#,
                schema = self.schema
            ))
            .bind(event.organisation_id.map(|id| id.to_string())),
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
                "Description","Hash","PreviousAuditEntryHash","OrganisationId")
               VALUES ($1::uuid,$2,$3,$4,$5,$6::timestamptz,$7,$8,$9,$10::uuid)"#,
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
                .bind(event.organisation_id.map(|id| id.to_string())),
            execute
        )
        .map_err(|error| KoloError::Store(format!("append_audit: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(())
    }
}

impl PostgresStore {
    pub async fn audit_access_chain(
        &self,
        organisation_id: Option<LedgerId>,
        key: &[u8],
    ) -> Result<AuditReport, KoloError> {
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let rows = crate::rls_exec!(
            self,
            tx,
            sqlx::query(&format!(
                r#"SELECT "TableName","OperationType","RecordId","ChangedBy","ChangedByIp",
                          "Description","BeforeSnapshot"::text,"AfterSnapshot"::text,
                          "Hash","PreviousAuditEntryHash","ChangedAt"
                   FROM {schema}."FinanceAuditEntries"
                   WHERE "OrganisationId" IS NOT DISTINCT FROM $1::uuid
                   ORDER BY "ChangedAt" ASC, "Id" ASC"#,
                schema = self.schema
            ))
            .bind(organisation_id.map(|id| id.to_string())),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("audit_access_chain: {error}")))?;
        self.commit_if_rls(tx).await?;

        let mut report = AuditReport {
            entries_checked: rows.len(),
            ..AuditReport::default()
        };
        let mut previous = AUDIT_GENESIS_HASH.to_owned();
        for (index, row) in rows.iter().enumerate() {
            let stored_previous: String = row.get("PreviousAuditEntryHash");
            if stored_previous != previous {
                report.failures.push(AuditFailure {
                    sequence_number: index as i64 + 1,
                    kind: AuditFailureKind::PreviousHashMismatch,
                    expected: Some(previous.clone()),
                    actual: Some(stored_previous),
                });
            }
            let preimage = format!(
                "{AUDIT_CHAIN_VERSION}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                row.get::<String, _>("TableName"),
                row.get::<String, _>("OperationType"),
                row.get::<String, _>("RecordId"),
                row.get::<String, _>("ChangedBy"),
                row.get::<Option<String>, _>("ChangedByIp")
                    .unwrap_or_default(),
                row.get::<Option<String>, _>("Description")
                    .unwrap_or_default(),
                row.get::<Option<String>, _>("BeforeSnapshot")
                    .unwrap_or_default(),
                row.get::<Option<String>, _>("AfterSnapshot")
                    .unwrap_or_default(),
                previous,
            );
            let expected = compute_audit_hex(&preimage, key);
            let stored: String = row.get("Hash");
            if !expected.eq_ignore_ascii_case(&stored) {
                report.failures.push(AuditFailure {
                    sequence_number: index as i64 + 1,
                    kind: AuditFailureKind::HashMismatch,
                    expected: Some(expected),
                    actual: Some(stored),
                });
            }
            previous = row.get::<String, _>("Hash");
        }
        Ok(report)
    }
}
