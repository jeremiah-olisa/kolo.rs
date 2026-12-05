//! Read path: authoritative balances, snapshot + delta balances, and the
//! filtered/keyset journal query. All SQL lives here; `kolo-service` never
//! imports a driver.

use std::collections::{BTreeMap, HashMap};

use async_trait::async_trait;
use kolo_core::ports::LedgerReadStore;
use kolo_core::reads::{
    balance_from_snapshot, natural_balance, AccountRow, BalanceDelta, BalanceMode, BalanceQuery,
    BalanceReading, BalanceSnapshot, BalanceSource, GeneralLedgerRow, JournalCursor,
    JournalEntryReferenceInfo, JournalFilter, JournalPage, JournalPageRequest, JournalSortField,
    ReconciliationDifference, ReconciliationReport, SnapshotDriftRecord, SnapshotScanRequest,
    SnapshotVerificationReport, SortDirection, TrialBalanceRow,
};
use kolo_core::records::{AccountPostingSides, AccountType, JournalEntryV3, JournalLineV3};
use kolo_core::{KoloError, LedgerId, Money, Timestamp};
use sqlx::postgres::{PgRow, Postgres};
use sqlx::{QueryBuilder, Row};

use crate::constants::{DEFAULT_SNAPSHOT_SAMPLE_SIZE, MAX_SNAPSHOT_SAMPLE_SIZE};
use crate::store::{account_type_from_text, parse_ledger_id};
use crate::PostgresStore;

#[async_trait]
impl LedgerReadStore for PostgresStore {
    async fn read_balance(&self, query: BalanceQuery) -> Result<BalanceReading, KoloError> {
        let through_sequence = match query.through_sequence {
            Some(sequence) => sequence,
            None => {
                self.attributed_head_sequence(query.organisation_id, query.book_id)
                    .await?
            }
        };

        let account_type = self
            .account_type(query.organisation_id, query.account_id)
            .await?;

        let (snapshot, deltas) = self.load_reading_parts(&query, through_sequence).await?;

        let (net, snapshot_sequence, delta_lines) = balance_from_snapshot(snapshot, &deltas)?;
        let natural = natural_balance(account_type, net)?;
        let source = if snapshot_sequence.is_some() {
            BalanceSource::Snapshot
        } else {
            BalanceSource::Authoritative
        };

        Ok(BalanceReading {
            account_id: query.account_id,
            account_type,
            through_sequence,
            net_debit_positive: net,
            natural_balance: natural,
            source,
            snapshot_sequence,
            delta_lines,
        })
    }

    async fn list_journal_entries(
        &self,
        request: JournalPageRequest,
    ) -> Result<JournalPage<JournalEntryV3>, KoloError> {
        request.filter.validate()?;
        let page_size = request.capped_page_size();
        let cursor = request.cursor()?;
        let fetch = page_size + 1;

        let mut builder = QueryBuilder::<Postgres>::new(self.entry_select());
        push_filters(&mut builder, &request.filter);
        if let Some(cursor) = &cursor {
            push_cursor_filter(&mut builder, cursor, request.sort, request.direction);
        }
        push_order_by(&mut builder, request.sort, request.direction);
        builder.push(" LIMIT ").push_bind(fetch as i64);

        let mut tx = self
            .tenant_tx_if_rls(request.filter.organisation_id)
            .await?;
        let rows = crate::rls_exec!(self, tx, builder.build(), fetch_all)
            .map_err(|error| KoloError::Store(format!("list_journal_entries: {error}")))?;

        let has_more = rows.len() > page_size;
        let rows: Vec<&PgRow> = rows.iter().take(page_size).collect();
        let ids: Vec<String> = rows.iter().map(|row| row.get::<String, _>(0)).collect();
        let mut lines = self.lines_by_entry_scoped(tx.as_mut(), &ids).await?;
        self.commit_if_rls(tx).await?;
        let items = rows
            .iter()
            .map(|row| {
                entry_from_row(
                    row,
                    lines.remove(&row.get::<String, _>(0)).unwrap_or_default(),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;

        let total_count = self.count_entries(&request.filter).await?;
        let next_reference = page_next_reference(has_more, &items)?;
        let previous_reference = page_previous_reference(cursor.as_ref(), &items)?;

        Ok(JournalPage {
            items,
            total_count,
            page_size,
            has_previous: cursor.is_some(),
            has_next: has_more,
            next_reference,
            previous_reference,
        })
    }

    async fn get_journal_entry(
        &self,
        organisation_id: Option<LedgerId>,
        entry_id: LedgerId,
    ) -> Result<Option<JournalEntryV3>, KoloError> {
        let mut builder = QueryBuilder::<Postgres>::new(self.entry_select());
        push_attributed_organisation_filter(&mut builder, organisation_id);
        builder
            .push(" AND e.\"Id\" = ")
            .push_bind(entry_id.to_string())
            .push("::uuid");
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let row = crate::rls_exec!(self, tx, builder.build(), fetch_optional)
            .map_err(|error| KoloError::Store(format!("get_journal_entry: {error}")))?;
        let Some(row) = row else {
            self.commit_if_rls(tx).await?;
            return Ok(None);
        };
        let id: String = row.get(0);
        let mut lines = self.lines_by_entry_scoped(tx.as_mut(), &[id]).await?;
        self.commit_if_rls(tx).await?;
        let lines = lines.remove(&row.get::<String, _>(0)).unwrap_or_default();
        entry_from_row(&row, lines).map(Some)
    }

    async fn trial_balance(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: Option<LedgerId>,
        period: Option<(Timestamp, Timestamp)>,
    ) -> Result<Vec<TrialBalanceRow>, KoloError> {
        // Two correlated per-account aggregates. The tenant/book/date filters
        // are real predicates on the joined rows (not CASE arms), so the
        // planner can resolve each account through an index. The previous
        // `LEFT JOIN ... GROUP BY` shape forced a full scan of JournalLines
        // because the tenant filter never bounded the join input.
        let entry_predicate = optional_attributed_org_predicate(&self.schema, "$1");
        let sql = format!(
            "SELECT a.\"Id\"::text, a.\"Code\", a.\"Name\", a.\"Type\", \
                    COALESCE((SELECT SUM(l.\"Amount\") \
                              FROM {schema}.\"JournalLines\" l \
                              JOIN {schema}.\"JournalEntries\" e ON e.\"Id\" = l.\"JournalEntryId\" \
                              WHERE l.\"AccountId\" = a.\"Id\" AND l.\"EntryType\" = 'Debit' \
                                AND {entry_predicate} \
                                AND ($2::uuid IS NULL OR e.\"BookId\" = $2::uuid) \
                                AND ($3::timestamptz IS NULL OR (e.\"EntryDate\" >= $3::timestamptz \
                                     AND e.\"EntryDate\" < $4::timestamptz))), 0)::numeric(20,8)::text, \
                    COALESCE((SELECT SUM(l.\"Amount\") \
                              FROM {schema}.\"JournalLines\" l \
                              JOIN {schema}.\"JournalEntries\" e ON e.\"Id\" = l.\"JournalEntryId\" \
                              WHERE l.\"AccountId\" = a.\"Id\" AND l.\"EntryType\" = 'Credit' \
                                AND {entry_predicate} \
                                AND ($2::uuid IS NULL OR e.\"BookId\" = $2::uuid) \
                                AND ($3::timestamptz IS NULL OR (e.\"EntryDate\" >= $3::timestamptz \
                                     AND e.\"EntryDate\" < $4::timestamptz))), 0)::numeric(20,8)::text \
             FROM {schema}.\"Accounts\" a \
             WHERE ($1::uuid IS NULL OR a.\"OrganisationId\" = $1::uuid OR a.\"IsSystem\") \
             ORDER BY a.\"Code\"",
            schema = self.schema,
            entry_predicate = entry_predicate,
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let rows = crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(book_id.map(|id| id.to_string()))
                .bind(period.map(|(start, _)| start.format_dotnet_o()))
                .bind(period.map(|(_, end)| end.format_dotnet_o())),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("trial_balance: {error}")))?;
        self.commit_if_rls(tx).await?;
        rows.into_iter()
            .map(|row| trial_balance_row(&row))
            .collect()
    }

    async fn list_accounts(
        &self,
        organisation_id: Option<LedgerId>,
        metadata_filter: Option<&str>,
    ) -> Result<Vec<AccountRow>, KoloError> {
        let sql = format!(
            "SELECT a.\"Id\"::text, a.\"OrganisationId\"::text, a.\"Code\", a.\"Name\", a.\"Type\", \
                    a.\"Currency\", a.\"IsSystem\", \
                    (extract(epoch from a.\"CreatedAt\")*1000000)::bigint, \
                    a.\"ParentAccountId\"::text, a.\"MetadataJson\"::text, \
                    a.\"AllowNegativeBalance\", a.\"AllowContraNormalPosting\", a.\"MinimumBalance\"::text, \
                    a.\"MaximumBalance\"::text, a.\"MinimumTransactionAmount\"::text, \
                    a.\"MaximumTransactionAmount\"::text, a.\"AllowedPostingSides\", \
                    (extract(epoch from a.\"UpdatedAt\")*1000000)::bigint, a.\"Path\" \
             FROM {schema}.\"Accounts\" a \
             WHERE (a.\"OrganisationId\" IS NOT DISTINCT FROM $1::uuid OR a.\"IsSystem\") \
               AND ($2::text IS NULL OR (a.\"MetadataJson\" IS NOT NULL \
                    AND a.\"MetadataJson\"::jsonb @> $2::text::jsonb)) \
             ORDER BY a.\"Code\"",
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let rows = crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(metadata_filter),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("list_accounts: {error}")))?;
        self.commit_if_rls(tx).await?;
        rows.into_iter().map(|row| account_row(&row)).collect()
    }

    async fn next_sequence_number(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<i64, KoloError> {
        Ok(self.head_sequence(organisation_id, None).await? + 1)
    }

    async fn general_ledger(
        &self,
        organisation_id: Option<LedgerId>,
        account_id: LedgerId,
        book_id: Option<LedgerId>,
        from_sequence: Option<i64>,
        to_sequence: Option<i64>,
    ) -> Result<Vec<GeneralLedgerRow>, KoloError> {
        let entry_predicate = optional_attributed_org_predicate(&self.schema, "$2");
        let sql = format!(
            "SELECT e.\"Id\"::text, e.\"SequenceNumber\", \
                    (extract(epoch from e.\"EntryDate\")*1000000)::bigint, e.\"Reference\", \
                    e.\"Description\", l.\"AccountId\"::text, l.\"Amount\"::text, l.\"EntryType\", \
                    l.\"Currency\", l.\"BalanceBefore\"::text, l.\"BalanceAfter\"::text \
             FROM {schema}.\"JournalLines\" l \
             JOIN {schema}.\"JournalEntries\" e ON e.\"Id\" = l.\"JournalEntryId\" \
             WHERE l.\"AccountId\" = $1::uuid \
               AND {entry_predicate} \
               AND ($3::uuid IS NULL OR e.\"BookId\" = $3::uuid) \
               AND ($4::bigint IS NULL OR e.\"SequenceNumber\" >= $4::bigint) \
               AND ($5::bigint IS NULL OR e.\"SequenceNumber\" <= $5::bigint) \
             ORDER BY e.\"SequenceNumber\", l.\"Id\"",
            schema = self.schema,
            entry_predicate = entry_predicate,
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let rows = crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(account_id.to_string())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(book_id.map(|id| id.to_string()))
                .bind(from_sequence)
                .bind(to_sequence),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("general_ledger: {error}")))?;
        self.commit_if_rls(tx).await?;
        rows.into_iter()
            .map(|row| general_ledger_row(&row))
            .collect()
    }

    async fn entry_reference(
        &self,
        organisation_id: Option<LedgerId>,
        reference: &str,
    ) -> Result<Option<JournalEntryReferenceInfo>, KoloError> {
        let mut builder = QueryBuilder::<Postgres>::new(self.entry_select());
        push_attributed_organisation_filter(&mut builder, organisation_id);
        builder
            .push(" AND e.\"Reference\" = ")
            .push_bind(reference.to_owned());
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let row = crate::rls_exec!(self, tx, builder.build(), fetch_optional)
            .map_err(|error| KoloError::Store(format!("entry_reference: {error}")))?;
        let Some(row) = row else {
            self.commit_if_rls(tx).await?;
            return Ok(None);
        };
        let entry_id = parse_ledger_id(row.get::<String, _>(0).as_str())?;
        let entry_predicate = optional_attributed_org_predicate(&self.schema, "$2");
        let reversed_by: Option<String> = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar(&format!(
                "SELECT e.\"Id\"::text FROM {schema}.\"JournalEntries\" e \
                 WHERE e.\"ReversedEntryId\" = $1::uuid \
                   AND {entry_predicate} LIMIT 1",
                schema = self.schema,
                entry_predicate = entry_predicate,
            ))
            .bind(entry_id.to_string())
            .bind(organisation_id.map(|id| id.to_string())),
            fetch_optional
        )
        .map_err(|error| KoloError::Store(format!("entry_reference: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(Some(JournalEntryReferenceInfo {
            entry_id,
            reference: row.get(2),
            is_reversal: row.get(23),
            is_reversed: reversed_by.is_some(),
            reversed_by_entry_id: reversed_by.as_deref().map(parse_ledger_id).transpose()?,
            created_at: micros_to_timestamp(row.get(20)),
        }))
    }

    async fn reconcile_books(
        &self,
        organisation_id: Option<LedgerId>,
        source_book_id: LedgerId,
        target_book_id: LedgerId,
    ) -> Result<ReconciliationReport, KoloError> {
        let source = self
            .trial_balance(organisation_id, Some(source_book_id), None)
            .await?;
        let target = self
            .trial_balance(organisation_id, Some(target_book_id), None)
            .await?;
        let source_map: std::collections::HashMap<_, _> = source
            .iter()
            .map(|row| (row.account_id, row.balance))
            .collect();
        let target_map: std::collections::HashMap<_, _> = target
            .iter()
            .map(|row| (row.account_id, row.balance))
            .collect();
        let mut ids: Vec<LedgerId> = source_map
            .keys()
            .chain(target_map.keys())
            .copied()
            .collect();
        ids.sort();
        ids.dedup();
        let zero = Money::from_units(0, Money::DEFAULT_SCALE);
        let mut differences = Vec::new();
        let mut total = zero;
        for account_id in ids {
            let source_amount = source_map.get(&account_id).copied().unwrap_or(zero);
            let target_amount = target_map.get(&account_id).copied().unwrap_or(zero);
            let difference = source_amount.checked_sub(target_amount)?;
            if !difference.is_zero() {
                total = total.checked_add(difference)?;
                differences.push(ReconciliationDifference {
                    account_id,
                    source_amount,
                    target_amount,
                    difference,
                });
            }
        }
        Ok(ReconciliationReport {
            source_book_id,
            target_book_id,
            is_balanced: differences.is_empty(),
            differences,
            total_difference: total,
        })
    }

    async fn upsert_balance_snapshot(&self, snapshot: BalanceSnapshot) -> Result<(), KoloError> {
        let sql = format!(
            "INSERT INTO {schema}.\"BalanceSnapshots\" \
             (\"OrganisationId\", \"BookId\", \"AccountId\", \"ThroughSequenceNumber\", \
              \"NetDebitPositive\", \"ChainHash\", \"RowHash\") \
             VALUES ($1::uuid, $2::uuid, $3::uuid, $4::bigint, $5::numeric, $6, $7) \
             ON CONFLICT DO NOTHING",
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(snapshot.organisation_id).await?;
        crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(snapshot.organisation_id.map(|id| id.to_string()))
                .bind(snapshot.book_id.to_string())
                .bind(snapshot.account_id.to_string())
                .bind(snapshot.through_sequence)
                .bind(snapshot.net_debit_positive.format_f8())
                .bind(snapshot.chain_hash.clone())
                .bind(kolo_core::hash::snapshot_row_hash(
                    snapshot.organisation_id.map(|id| id.to_string()).as_deref(),
                    &snapshot.book_id.to_string(),
                    &snapshot.account_id.to_string(),
                    snapshot.through_sequence,
                    &snapshot.net_debit_positive.format_f8(),
                    &snapshot.chain_hash,
                )),
            execute
        )
        .map_err(|error| KoloError::Store(format!("upsert_balance_snapshot: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(())
    }

    async fn verify_snapshots(
        &self,
        request: SnapshotScanRequest,
    ) -> Result<SnapshotVerificationReport, KoloError> {
        let sample_size = request
            .sample_size
            .unwrap_or(DEFAULT_SNAPSHOT_SAMPLE_SIZE)
            .clamp(1, MAX_SNAPSHOT_SAMPLE_SIZE);
        let rows = self.stored_snapshots(&request, sample_size).await?;
        let mut drift = Vec::new();

        for (book_id, account_id, through_sequence, stored, stored_hash) in &rows {
            let expected = self
                .read_balance(BalanceQuery {
                    organisation_id: request.organisation_id,
                    book_id: Some(*book_id),
                    account_id: *account_id,
                    through_sequence: Some(*through_sequence),
                    mode: BalanceMode::Authoritative,
                })
                .await?
                .net_debit_positive;
            let chain_hash_ok = self
                .snapshot_hash_matches(
                    request.organisation_id,
                    *book_id,
                    *through_sequence,
                    stored_hash,
                )
                .await?;
            if expected.format_f8() != stored.format_f8() || !chain_hash_ok {
                drift.push(SnapshotDriftRecord {
                    book_id: *book_id,
                    account_id: *account_id,
                    through_sequence: *through_sequence,
                    expected,
                    stored: *stored,
                    chain_hash_ok,
                });
            }
        }

        Ok(SnapshotVerificationReport {
            checked: rows.len(),
            ok: drift.is_empty(),
            drift,
        })
    }
}

impl PostgresStore {
    /// Recompute a snapshot against full history. This is an audit/job method,
    /// not the read path: a snapshot read is O(delta), verification is O(history).
    pub async fn verify_balance_snapshot(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: LedgerId,
        account_id: LedgerId,
        through_sequence: i64,
    ) -> Result<bool, KoloError> {
        let Some((snapshot_sequence, snapshot_balance, chain_hash, _row_hash)) = self
            .latest_snapshot(organisation_id, Some(book_id), account_id, through_sequence)
            .await?
        else {
            return Ok(false);
        };
        self.snapshot_matches_full(
            organisation_id,
            book_id,
            account_id,
            snapshot_sequence,
            snapshot_balance,
            &chain_hash,
        )
        .await
    }

    /// Build and persist a snapshot at `through_sequence` from authoritative
    /// rows. This is a derived read-model write; it never touches journal rows.
    /// Callers should run it outside the posting transaction (job or lazy read
    /// miss), because `BalanceGuard` must stay authoritative.
    pub async fn build_balance_snapshot(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: LedgerId,
        account_id: LedgerId,
        through_sequence: i64,
    ) -> Result<BalanceSnapshot, KoloError> {
        let reading = self
            .read_balance(BalanceQuery {
                organisation_id,
                book_id: Some(book_id),
                account_id,
                through_sequence: Some(through_sequence),
                mode: BalanceMode::Authoritative,
            })
            .await?;

        let chain_hash = self
            .snapshot_chain_hash(organisation_id, book_id, through_sequence)
            .await?;

        let snapshot = BalanceSnapshot {
            organisation_id,
            book_id,
            account_id,
            through_sequence,
            net_debit_positive: reading.net_debit_positive,
            chain_hash,
        };
        self.upsert_balance_snapshot(snapshot.clone()).await?;
        Ok(snapshot)
    }

    pub(crate) fn entry_select(&self) -> String {
        format!(
            "SELECT e.\"Id\"::text, e.\"SequenceNumber\", e.\"Reference\", e.\"Description\", \
             e.\"PreviousHash\", e.\"Source\", e.\"SignatureVersion\", e.\"OrganisationId\"::text, \
             e.\"BookId\"::text, e.\"KeyId\", e.\"CreatedByUserId\", e.\"CreatedByUserName\", \
             e.\"ApprovedByUserId\", (extract(epoch from e.\"ApprovedAt\")*1000000)::bigint, \
             e.\"ReversedEntryId\"::text, \
             e.\"ReversalReason\", e.\"CorrelationId\", e.\"RequestIp\", e.\"UserAgent\", \
             (extract(epoch from e.\"EntryDate\")*1000000)::bigint, \
             (extract(epoch from e.\"CreatedAt\")*1000000)::bigint, e.\"Metadata\"::text, e.\"Hash\", e.\"IsReversal\" \
             FROM {schema}.\"JournalEntries\" e WHERE 1=1",
            schema = self.schema
        )
    }

    /// The chain hash the snapshot anchors to: newest entry for the book at or
    /// before `through_sequence`.
    async fn snapshot_chain_hash(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: LedgerId,
        through_sequence: i64,
    ) -> Result<String, KoloError> {
        let entry_predicate = optional_attributed_org_predicate(&self.schema, "$1");
        let sql = format!(
            "SELECT e.\"Hash\" FROM {schema}.\"JournalEntries\" e \
             WHERE {entry_predicate} \
               AND e.\"BookId\" = $2::uuid AND e.\"SequenceNumber\" <= $3::bigint \
             ORDER BY e.\"SequenceNumber\" DESC LIMIT 1",
            schema = self.schema,
            entry_predicate = entry_predicate,
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let hash = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar::<_, String>(sql.as_str())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(book_id.to_string())
                .bind(through_sequence),
            fetch_optional
        )
        .map_err(|error| KoloError::Store(format!("build_balance_snapshot: {error}")))?;
        self.commit_if_rls(tx).await?;
        hash.ok_or_else(|| {
            KoloError::NotFound(format!(
                "no journal entry at or before sequence {through_sequence}"
            ))
        })
    }

    /// Resolve the snapshot and delta window for one balance reading.
    ///
    /// A stored prefix is used only after it has been checked against the
    /// chain head and a full recompute. A drifted row is ignored, so snapshot
    /// mode can never serve tampered data; it falls back to authoritative SQL.
    async fn load_reading_parts(
        &self,
        query: &BalanceQuery,
        through_sequence: i64,
    ) -> Result<(Option<(i64, Money)>, Vec<BalanceDelta>), KoloError> {
        if query.is_snapshot_safe() {
            if let Some(parts) = self
                .load_verified_snapshot_parts(query, through_sequence)
                .await?
            {
                return Ok(parts);
            }
        }
        let deltas = self
            .list_deltas(
                query.organisation_id,
                query.book_id,
                query.account_id,
                0,
                through_sequence,
            )
            .await?;
        Ok((None, deltas))
    }

    async fn load_verified_snapshot_parts(
        &self,
        query: &BalanceQuery,
        through_sequence: i64,
    ) -> Result<Option<(Option<(i64, Money)>, Vec<BalanceDelta>)>, KoloError> {
        let Some(book_id) = query.book_id else {
            return Ok(None);
        };
        let Some((snapshot_sequence, stored, chain_hash, row_hash)) = self
            .latest_snapshot(
                query.organisation_id,
                Some(book_id),
                query.account_id,
                through_sequence,
            )
            .await?
        else {
            return Ok(None);
        };
        // O(1) tamper check: the row hash binds the stored balance to the
        // chain anchor. A missing or mismatched hash is unservable; the caller
        // falls back to authoritative SQL. The full recompute lives in
        // `audit.verify_snapshots`, never on the read path.
        let expected_hash = kolo_core::hash::snapshot_row_hash(
            query.organisation_id.map(|id| id.to_string()).as_deref(),
            &book_id.to_string(),
            &query.account_id.to_string(),
            snapshot_sequence,
            &stored.format_f8(),
            &chain_hash,
        );
        if row_hash.as_deref() != Some(expected_hash.as_str()) {
            return Ok(None);
        }
        let deltas = self
            .list_deltas(
                query.organisation_id,
                Some(book_id),
                query.account_id,
                snapshot_sequence,
                through_sequence,
            )
            .await?;
        Ok(Some((Some((snapshot_sequence, stored)), deltas)))
    }

    /// True when a snapshot's stored balance and chain anchor both match the
    /// authoritative rows at its sequence. Read-only; never repairs.
    async fn snapshot_matches_full(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: LedgerId,
        account_id: LedgerId,
        through_sequence: i64,
        stored: Money,
        stored_chain_hash: &str,
    ) -> Result<bool, KoloError> {
        if !self
            .snapshot_hash_matches(
                organisation_id,
                book_id,
                through_sequence,
                stored_chain_hash,
            )
            .await?
        {
            return Ok(false);
        }
        let deltas = self
            .list_deltas(
                organisation_id,
                Some(book_id),
                account_id,
                0,
                through_sequence,
            )
            .await?;
        let (full, _, _) = balance_from_snapshot(None, &deltas)?;
        Ok(full.format_f8() == stored.format_f8())
    }

    async fn snapshot_hash_matches(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: LedgerId,
        through_sequence: i64,
        stored_chain_hash: &str,
    ) -> Result<bool, KoloError> {
        match self
            .snapshot_chain_hash(organisation_id, book_id, through_sequence)
            .await
        {
            Ok(expected) => Ok(expected == stored_chain_hash),
            Err(KoloError::NotFound(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Read a bounded page of stored snapshot prefixes for the scan.
    async fn stored_snapshots(
        &self,
        request: &SnapshotScanRequest,
        limit: usize,
    ) -> Result<Vec<(LedgerId, LedgerId, i64, Money, String)>, KoloError> {
        let sql = format!(
            "SELECT s.\"BookId\"::text, s.\"AccountId\"::text, \
                    s.\"ThroughSequenceNumber\", s.\"NetDebitPositive\"::text, s.\"ChainHash\" \
             FROM {schema}.\"BalanceSnapshots\" s \
             WHERE COALESCE(s.\"OrganisationId\", '00000000-0000-0000-0000-000000000000'::uuid) \
                   = COALESCE($1::uuid, '00000000-0000-0000-0000-000000000000'::uuid) \
               AND ($2::uuid IS NULL OR s.\"BookId\" = $2::uuid) \
               AND ($3::uuid IS NULL OR s.\"AccountId\" = $3::uuid) \
               AND ($4::bigint IS NULL OR s.\"ThroughSequenceNumber\" <= $4::bigint) \
             ORDER BY s.\"BookId\", s.\"AccountId\", s.\"ThroughSequenceNumber\" \
             LIMIT $5::bigint",
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(request.organisation_id).await?;
        let rows = crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(request.organisation_id.map(|id| id.to_string()))
                .bind(request.book_id.map(|id| id.to_string()))
                .bind(request.account_id.map(|id| id.to_string()))
                .bind(request.through_sequence)
                .bind(limit as i64),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("verify_snapshots: {error}")))?;
        self.commit_if_rls(tx).await?;
        rows.into_iter()
            .map(|row| {
                Ok((
                    parse_ledger_id(row.get::<String, _>(0).as_str())?,
                    parse_ledger_id(row.get::<String, _>(1).as_str())?,
                    row.get::<i64, _>(2),
                    Money::parse(row.get::<String, _>(3).as_str())?,
                    row.get::<String, _>(4),
                ))
            })
            .collect()
    }

    async fn head_sequence(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: Option<LedgerId>,
    ) -> Result<i64, KoloError> {
        let sql = format!(
            "SELECT COALESCE(MAX(e.\"SequenceNumber\"), 0)::bigint \
             FROM {schema}.\"JournalEntries\" e \
             WHERE ($1::uuid IS NULL OR e.\"OrganisationId\" = $1::uuid) \
               AND ($2::uuid IS NULL OR e.\"BookId\" = $2::uuid)",
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let seq = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar::<_, i64>(sql.as_str())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(book_id.map(|id| id.to_string())),
            fetch_one
        )
        .map_err(|error| KoloError::Store(format!("head_sequence: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(seq)
    }

    /// Highest sequence in the tenant's attributed view: its own entries plus
    /// legacy rows attributed through a tenant-owned leg. A legacy row can carry
    /// a sequence above the tenant band, so the balance window must span both.
    async fn attributed_head_sequence(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: Option<LedgerId>,
    ) -> Result<i64, KoloError> {
        let entry_predicate = optional_attributed_org_predicate(&self.schema, "$1");
        let sql = format!(
            "SELECT COALESCE(MAX(e.\"SequenceNumber\"), 0)::bigint \
             FROM {schema}.\"JournalEntries\" e \
             WHERE {entry_predicate} \
               AND ($2::uuid IS NULL OR e.\"BookId\" = $2::uuid)",
            schema = self.schema,
            entry_predicate = entry_predicate,
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let seq = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar::<_, i64>(sql.as_str())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(book_id.map(|id| id.to_string())),
            fetch_one
        )
        .map_err(|error| KoloError::Store(format!("attributed_head_sequence: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(seq)
    }

    async fn account_type(
        &self,
        organisation_id: Option<LedgerId>,
        account_id: LedgerId,
    ) -> Result<AccountType, KoloError> {
        let sql = format!(
            "SELECT a.\"Type\" FROM {schema}.\"Accounts\" a \
             WHERE a.\"Id\" = $1::uuid \
               AND ($2::uuid IS NULL \
                    OR a.\"OrganisationId\" IS NOT DISTINCT FROM $2::uuid OR a.\"IsSystem\")",
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let text = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar::<_, String>(sql.as_str())
                .bind(account_id.to_string())
                .bind(organisation_id.map(|id| id.to_string())),
            fetch_optional
        )
        .map_err(|error| KoloError::Store(format!("account_type: {error}")))?;
        self.commit_if_rls(tx).await?;
        let text =
            text.ok_or_else(|| KoloError::NotFound(format!("Account {account_id} not found.")))?;
        account_type_from_text(&text)
            .ok_or_else(|| KoloError::Store(format!("unknown account type {text:?}")))
    }

    async fn latest_snapshot(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: Option<LedgerId>,
        account_id: LedgerId,
        through_sequence: i64,
    ) -> Result<Option<(i64, Money, String, Option<String>)>, KoloError> {
        let sql = format!(
            "SELECT s.\"ThroughSequenceNumber\", s.\"NetDebitPositive\"::text, s.\"ChainHash\", s.\"RowHash\" \
             FROM {schema}.\"BalanceSnapshots\" s \
             WHERE COALESCE(s.\"OrganisationId\", '00000000-0000-0000-0000-000000000000'::uuid) \
                   = COALESCE($1::uuid, '00000000-0000-0000-0000-000000000000'::uuid) \
               AND s.\"BookId\" = $2::uuid \
               AND s.\"AccountId\" = $3::uuid \
               AND s.\"ThroughSequenceNumber\" <= $4::bigint \
             ORDER BY s.\"ThroughSequenceNumber\" DESC LIMIT 1",
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let row = crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(book_id.map(|id| id.to_string()))
                .bind(account_id.to_string())
                .bind(through_sequence),
            fetch_optional
        )
        .map_err(|error| KoloError::Store(format!("latest_snapshot: {error}")))?;
        self.commit_if_rls(tx).await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let sequence: i64 = row.get(0);
        let balance: String = row.get(1);
        let chain_hash: String = row.get(2);
        let row_hash: Option<String> = row.try_get(3).ok().flatten();
        Ok(Some((
            sequence,
            Money::parse(&balance)?,
            chain_hash,
            row_hash,
        )))
    }

    async fn list_deltas(
        &self,
        organisation_id: Option<LedgerId>,
        book_id: Option<LedgerId>,
        account_id: LedgerId,
        after_sequence: i64,
        through_sequence: i64,
    ) -> Result<Vec<BalanceDelta>, KoloError> {
        let entry_predicate = optional_attributed_org_predicate(&self.schema, "$2");
        let sql = format!(
            "SELECT e.\"SequenceNumber\", l.\"Amount\"::text, l.\"EntryType\" \
             FROM {schema}.\"JournalLines\" l \
             JOIN {schema}.\"JournalEntries\" e ON e.\"Id\" = l.\"JournalEntryId\" \
             WHERE l.\"AccountId\" = $1::uuid \
               AND {entry_predicate} \
               AND ($3::uuid IS NULL OR e.\"BookId\" = $3::uuid) \
               AND e.\"SequenceNumber\" > $4::bigint \
               AND e.\"SequenceNumber\" <= $5::bigint \
             ORDER BY e.\"SequenceNumber\", l.\"Id\"",
            schema = self.schema,
            entry_predicate = entry_predicate,
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let rows = crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(account_id.to_string())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(book_id.map(|id| id.to_string()))
                .bind(after_sequence)
                .bind(through_sequence),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("list_deltas: {error}")))?;
        self.commit_if_rls(tx).await?;
        rows.into_iter()
            .map(|row| {
                Ok(BalanceDelta {
                    sequence_number: row.get(0),
                    amount: Money::parse(row.get::<String, _>(1).as_str())?,
                    is_debit: row.get::<String, _>(2) == "Debit",
                })
            })
            .collect()
    }

    async fn count_entries(&self, filter: &JournalFilter) -> Result<usize, KoloError> {
        let mut builder =
            QueryBuilder::<Postgres>::new(format!("SELECT COUNT(*) FROM {}.", self.schema));
        builder.push("\"JournalEntries\" e WHERE 1=1");
        push_filters(&mut builder, filter);
        let mut tx = self.tenant_tx_if_rls(filter.organisation_id).await?;
        let count: i64 = crate::rls_exec!(self, tx, builder.build_query_scalar(), fetch_one)
            .map_err(|error| KoloError::Store(format!("count_entries: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(count as usize)
    }

    pub(crate) async fn lines_by_entry_scoped(
        &self,
        mut tx: Option<&mut sqlx::Transaction<'_, Postgres>>,
        ids: &[String],
    ) -> Result<HashMap<String, Vec<JournalLineV3>>, KoloError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let sql = format!(
            "SELECT l.\"JournalEntryId\"::text, l.\"Id\"::text, l.\"AccountId\"::text, \
             l.\"Amount\"::text, l.\"EntryType\", l.\"Currency\", l.\"BalanceBefore\"::text, \
             l.\"BalanceAfter\"::text, l.\"Description\", l.\"CreatedByUserId\", l.\"MetadataJson\"::text, \
             a.\"Type\" \
             FROM {schema}.\"JournalLines\" l \
             JOIN {schema}.\"Accounts\" a ON a.\"Id\" = l.\"AccountId\" \
             WHERE l.\"JournalEntryId\" = ANY($1::uuid[]) \
             ORDER BY l.\"Id\"",
            schema = self.schema
        );
        let rows = match tx.as_mut() {
            Some(t) => {
                sqlx::query(sql.as_str())
                    .bind(ids)
                    .fetch_all(&mut ***t)
                    .await
            }
            None => {
                sqlx::query(sql.as_str())
                    .bind(ids)
                    .fetch_all(&self.pool)
                    .await
            }
        }
        .map_err(|error| KoloError::Store(format!("lines_by_entry: {error}")))?;
        let mut grouped: HashMap<String, Vec<JournalLineV3>> = HashMap::new();
        for row in rows {
            let entry_id: String = row.get(0);
            grouped
                .entry(entry_id)
                .or_default()
                .push(journal_line_from_row(&row)?);
        }
        Ok(grouped)
    }
}

/// Keyset predicate for the requested sort order and cursor.
fn push_cursor_filter(
    builder: &mut QueryBuilder<'_, Postgres>,
    cursor: &JournalCursor,
    sort: JournalSortField,
    direction: SortDirection,
) {
    let entry_date = cursor.entry_date.clone();
    match (sort, direction) {
        (JournalSortField::EntryDate, SortDirection::Descending) => {
            builder
                .push(" AND (e.\"EntryDate\", e.\"SequenceNumber\") < (")
                .push_bind(entry_date)
                .push("::timestamptz, ")
                .push_bind(cursor.sequence_number)
                .push("::bigint)");
        }
        (JournalSortField::EntryDate, SortDirection::Ascending) => {
            builder
                .push(" AND (e.\"EntryDate\", e.\"SequenceNumber\") > (")
                .push_bind(entry_date)
                .push("::timestamptz, ")
                .push_bind(cursor.sequence_number)
                .push("::bigint)");
        }
        (JournalSortField::SequenceNumber, SortDirection::Descending) => {
            builder
                .push(" AND e.\"SequenceNumber\" < ")
                .push_bind(cursor.sequence_number)
                .push("::bigint");
        }
        (JournalSortField::SequenceNumber, SortDirection::Ascending) => {
            builder
                .push(" AND e.\"SequenceNumber\" > ")
                .push_bind(cursor.sequence_number)
                .push("::bigint");
        }
    }
}

fn push_order_by(
    builder: &mut QueryBuilder<'_, Postgres>,
    sort: JournalSortField,
    direction: SortDirection,
) {
    match (sort, direction) {
        (JournalSortField::EntryDate, SortDirection::Descending) => {
            builder.push(" ORDER BY e.\"EntryDate\" DESC, e.\"SequenceNumber\" DESC");
        }
        (JournalSortField::EntryDate, SortDirection::Ascending) => {
            builder.push(" ORDER BY e.\"EntryDate\" ASC, e.\"SequenceNumber\" ASC");
        }
        (JournalSortField::SequenceNumber, SortDirection::Descending) => {
            builder.push(" ORDER BY e.\"SequenceNumber\" DESC");
        }
        (JournalSortField::SequenceNumber, SortDirection::Ascending) => {
            builder.push(" ORDER BY e.\"SequenceNumber\" ASC");
        }
    }
}

fn page_next_reference(
    has_more: bool,
    items: &[JournalEntryV3],
) -> Result<Option<String>, KoloError> {
    if !has_more {
        return Ok(None);
    }
    items
        .last()
        .map(|entry| JournalCursor::new(entry.entry_date, entry.sequence_number).encode())
        .transpose()
}

fn page_previous_reference(
    cursor: Option<&JournalCursor>,
    items: &[JournalEntryV3],
) -> Result<Option<String>, KoloError> {
    if cursor.is_none() {
        return Ok(None);
    }
    items
        .first()
        .map(|entry| JournalCursor::new(entry.entry_date, entry.sequence_number).encode())
        .transpose()
}

fn push_filters(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    push_organisation_filter(builder, filter);
    push_book_filter(builder, filter);
    push_account_filter(builder, filter);
    push_account_code_filter(builder, filter);
    push_date_filter(builder, filter);
    push_sequence_filter(builder, filter);
    push_source_filter(builder, filter);
    push_reference_filter(builder, filter);
    push_user_filter(builder, filter);
    push_reversal_filter(builder, filter);
    push_currency_filter(builder, filter);
    push_metadata_filter(builder, filter);
}

fn push_organisation_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    push_attributed_organisation_filter(builder, filter.organisation_id);
}

/// The C# `ScopeToTenant` rule shared by every read path: a null organisation is
/// single-tenant mode and adds no predicate; otherwise the tenant sees its own
/// entries plus legacy rows (null organisation) attributed through a leg that
/// posts to an account the tenant owns.
fn push_attributed_organisation_filter(
    builder: &mut QueryBuilder<'_, Postgres>,
    organisation_id: Option<LedgerId>,
) {
    let Some(organisation_id) = organisation_id else {
        return;
    };
    let organisation = organisation_id.to_string();
    builder
        .push(" AND (e.\"OrganisationId\" = ")
        .push_bind(organisation.clone())
        .push("::uuid OR (e.\"OrganisationId\" IS NULL AND EXISTS (")
        .push("SELECT 1 FROM \"JournalLines\" al JOIN \"Accounts\" aa ON aa.\"Id\" = al.\"AccountId\" ")
        .push("WHERE al.\"JournalEntryId\" = e.\"Id\" AND aa.\"OrganisationId\" = ")
        .push_bind(organisation)
        .push("::uuid)))");
}

/// Raw-SQL form of [`push_attributed_organisation_filter`] bound to a
/// positional parameter such as `$1`; the caller supplies the schema.
fn attributed_org_predicate(schema: &str, org_parameter: &str) -> String {
    format!(
        "(e.\"OrganisationId\" = {org_parameter}::uuid \
         OR (e.\"OrganisationId\" IS NULL AND EXISTS (SELECT 1 \
             FROM {schema}.\"JournalLines\" al \
             JOIN {schema}.\"Accounts\" aa ON aa.\"Id\" = al.\"AccountId\" \
             WHERE al.\"JournalEntryId\" = e.\"Id\" \
               AND aa.\"OrganisationId\" = {org_parameter}::uuid)))"
    )
}

/// [`attributed_org_predicate`] with the single-tenant mode: a null organisation
/// applies no filter, matching the C# `ScopeToTenant(null)` behaviour.
fn optional_attributed_org_predicate(schema: &str, org_parameter: &str) -> String {
    format!(
        "({org_parameter}::uuid IS NULL OR {predicate})",
        predicate = attributed_org_predicate(schema, org_parameter)
    )
}

fn push_book_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if !filter.book_ids.is_empty() {
        let books: Vec<String> = filter.book_ids.iter().map(ToString::to_string).collect();
        builder
            .push(" AND e.\"BookId\" = ANY(")
            .push_bind(books)
            .push("::uuid[])");
    }
}

fn push_account_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if !filter.account_ids.is_empty() {
        let accounts: Vec<String> = filter.account_ids.iter().map(ToString::to_string).collect();
        builder
            .push(" AND EXISTS (SELECT 1 FROM \"JournalLines\" fl WHERE fl.\"JournalEntryId\" = e.\"Id\" AND fl.\"AccountId\" = ANY(")
            .push_bind(accounts)
            .push("::uuid[]))");
    }
}

fn push_account_code_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if !filter.account_codes.is_empty() {
        builder
            .push(" AND EXISTS (SELECT 1 FROM \"JournalLines\" fl JOIN \"Accounts\" fa ON fa.\"Id\" = fl.\"AccountId\" WHERE fl.\"JournalEntryId\" = e.\"Id\" AND fa.\"Code\" = ANY(")
            .push_bind(filter.account_codes.clone())
            .push("::text[]))");
    }
}

fn push_date_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if let Some(from) = filter.date_from {
        builder
            .push(" AND e.\"EntryDate\" >= ")
            .push_bind(from.format_dotnet_o())
            .push("::timestamptz");
    }
    if let Some(to) = filter.date_to {
        builder
            .push(" AND e.\"EntryDate\" <= ")
            .push_bind(to.format_dotnet_o())
            .push("::timestamptz");
    }
}

fn push_sequence_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if let Some(from) = filter.sequence_from {
        builder
            .push(" AND e.\"SequenceNumber\" >= ")
            .push_bind(from);
    }
    if let Some(to) = filter.sequence_to {
        builder.push(" AND e.\"SequenceNumber\" <= ").push_bind(to);
    }
}

fn push_source_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if let Some(source) = &filter.source {
        builder
            .push(" AND e.\"Source\" = ")
            .push_bind(source.clone());
    }
}

fn push_reference_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if let Some(reference) = &filter.reference_contains {
        builder
            .push(" AND strpos(e.\"Reference\", ")
            .push_bind(reference.clone())
            .push(") > 0");
    }
}

fn push_user_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if let Some(user) = &filter.created_by_user_id {
        builder
            .push(" AND e.\"CreatedByUserId\" = ")
            .push_bind(user.clone());
    }
}

fn push_reversal_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if let Some(is_reversal) = filter.is_reversal {
        builder
            .push(" AND e.\"IsReversal\" = ")
            .push_bind(is_reversal);
    }
}

fn push_currency_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if let Some(currency) = &filter.currency {
        builder
            .push(" AND EXISTS (SELECT 1 FROM \"JournalLines\" cl WHERE cl.\"JournalEntryId\" = e.\"Id\" AND cl.\"Currency\" = ")
            .push_bind(currency.clone())
            .push(")");
    }
}

fn push_metadata_filter(builder: &mut QueryBuilder<'_, Postgres>, filter: &JournalFilter) {
    if let Some(key) = &filter.metadata_key {
        builder
            .push(" AND e.\"Metadata\" ? ")
            .push_bind(key.clone());
    }
    if let (Some(key), Some(value)) = (&filter.metadata_key, &filter.metadata_value) {
        builder
            .push(" AND e.\"Metadata\"->>")
            .push_bind(key.clone())
            .push(" = ")
            .push_bind(value.clone());
    }
}

fn trial_balance_row(row: &PgRow) -> Result<TrialBalanceRow, KoloError> {
    let account_type = account_type_from_text(&row.get::<String, _>(3))
        .ok_or_else(|| KoloError::Store("unknown account type".to_owned()))?;
    let debit = Money::parse(row.get::<String, _>(4).as_str())?;
    let credit = Money::parse(row.get::<String, _>(5).as_str())?;
    let net = debit.checked_sub(credit)?;
    Ok(TrialBalanceRow {
        account_id: parse_ledger_id(row.get::<String, _>(0).as_str())?,
        code: row.get(1),
        name: row.get(2),
        account_type,
        debit,
        credit,
        balance: natural_balance(account_type, net)?,
    })
}

fn account_row(row: &PgRow) -> Result<AccountRow, KoloError> {
    Ok(AccountRow {
        id: parse_ledger_id(row.get::<String, _>(0).as_str())?,
        organisation_id: parse_optional_id(row.get(1))?,
        code: row.get(2),
        name: row.get(3),
        account_type: account_type_from_text(&row.get::<String, _>(4))
            .ok_or_else(|| KoloError::Store("unknown account type".to_owned()))?,
        currency: row.get(5),
        is_system: row.get(6),
        created_at: micros_to_timestamp(row.get(7)),
        updated_at: micros_to_timestamp(row.get(17)),
        parent_account_id: parse_optional_id(row.get(8))?,
        path: row.get(18),
        metadata_json: row.get(9),
        allow_negative_balance: row.get(10),
        allow_contra_normal_posting: row.get(11),
        minimum_balance: match row.get::<Option<String>, _>(12) {
            Some(value) => Some(Money::parse(&value)?),
            None => None,
        },
        maximum_balance: match row.get::<Option<String>, _>(13) {
            Some(value) => Some(Money::parse(&value)?),
            None => None,
        },
        minimum_transaction_amount: match row.get::<Option<String>, _>(14) {
            Some(value) => Some(Money::parse(&value)?),
            None => None,
        },
        maximum_transaction_amount: match row.get::<Option<String>, _>(15) {
            Some(value) => Some(Money::parse(&value)?),
            None => None,
        },
        allowed_posting_sides: AccountPostingSides::from_db_str(&row.get::<String, _>(16))
            .ok_or_else(|| KoloError::Store("unknown allowed posting sides".to_owned()))?,
    })
}

fn general_ledger_row(row: &PgRow) -> Result<GeneralLedgerRow, KoloError> {
    Ok(GeneralLedgerRow {
        entry_id: parse_ledger_id(row.get::<String, _>(0).as_str())?,
        sequence_number: row.get(1),
        entry_date: micros_to_timestamp(row.get(2)),
        reference: row.get(3),
        description: row.get(4),
        account_id: parse_ledger_id(row.get::<String, _>(5).as_str())?,
        amount: Money::parse(row.get::<String, _>(6).as_str())?,
        is_debit: row.get::<String, _>(7) == "Debit",
        currency: row.get(8),
        balance_before: Money::parse(row.get::<String, _>(9).as_str())?,
        balance_after: Money::parse(row.get::<String, _>(10).as_str())?,
    })
}

fn journal_line_from_row(row: &PgRow) -> Result<JournalLineV3, KoloError> {
    Ok(JournalLineV3 {
        id: parse_ledger_id(row.get::<String, _>(1).as_str())?,
        account_id: parse_ledger_id(row.get::<String, _>(2).as_str())?,
        amount: Money::parse(row.get::<String, _>(3).as_str())?,
        is_debit: row.get::<String, _>(4) == "Debit",
        currency: row.get(5),
        balance_before: Money::parse(row.get::<String, _>(6).as_str())?,
        balance_after: Money::parse(row.get::<String, _>(7).as_str())?,
        description: row.get(8),
        created_by_user_id: row.get(9),
        metadata_json: row.get(10),
        account_type: Some(
            account_type_from_text(&row.get::<String, _>(11)).ok_or_else(|| {
                KoloError::Store("unknown account type on journal line".to_owned())
            })?,
        ),
    })
}

pub(crate) fn entry_from_row(
    row: &PgRow,
    lines: Vec<JournalLineV3>,
) -> Result<JournalEntryV3, KoloError> {
    Ok(JournalEntryV3 {
        id: Some(parse_ledger_id(row.get::<String, _>(0).as_str())?),
        hash: Some(row.get::<String, _>(22)),
        sequence_number: row.get(1),
        reference: row.get(2),
        description: row.get(3),
        previous_hash: row.get(4),
        source: row.get(5),
        is_reversal: row.get(23),
        signature_version: row.get(6),
        organisation_id: parse_optional_id(row.get(7))?,
        book_id: parse_ledger_id(row.get::<String, _>(8).as_str())?,
        key_id: row.get(9),
        created_by_user_id: row.get(10),
        created_by_user_name: row.get(11),
        approved_by_user_id: row.get(12),
        approved_at: row.get::<Option<i64>, _>(13).map(micros_to_timestamp),
        reversed_entry_id: parse_optional_id(row.get(14))?,
        reversal_reason: row.get(15),
        correlation_id: row.get(16),
        request_ip: row.get(17),
        user_agent: row.get(18),
        entry_date: micros_to_timestamp(row.get(19)),
        created_at: micros_to_timestamp(row.get(20)),
        lines,
        metadata: parse_metadata(row.get(21))?,
    })
}

fn parse_optional_id(value: Option<String>) -> Result<Option<LedgerId>, KoloError> {
    value.as_deref().map(parse_ledger_id).transpose()
}

fn micros_to_timestamp(micros: i64) -> Timestamp {
    Timestamp::from_unix_nanos(i128::from(micros) * 1_000)
}

fn parse_metadata(value: Option<String>) -> Result<Option<BTreeMap<String, String>>, KoloError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_empty() {
        return Ok(None);
    }
    let json: serde_json::Value = serde_json::from_str(&value)?;
    let Some(object) = json.as_object() else {
        return Ok(None);
    };
    let mut metadata = BTreeMap::new();
    for (key, value) in object {
        let text = value.as_str().ok_or_else(|| {
            KoloError::Validation(format!(
                "metadata key {key:?} is not a string; v3 parity requires string values"
            ))
        })?;
        metadata.insert(key.clone(), text.to_owned());
    }
    Ok(Some(metadata))
}

#[cfg(test)]
mod tests;
