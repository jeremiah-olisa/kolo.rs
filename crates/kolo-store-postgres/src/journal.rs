//! Atomic journal write path: sequence allocation, authoritative balances,
//! v3 hash chain and entry/line insert in one `SERIALIZABLE` transaction.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use kolo_core::hash::{compute_entry_hash_v3, GENESIS_HASH, SIGNATURE_VERSION};
use kolo_core::ports::{JournalStore, NewJournalEntry, NewJournalLine, PostingKind};
use kolo_core::reads::natural_balance;
use kolo_core::records::{AccountPostingSides, AccountType, JournalEntryV3, JournalLineV3};
use kolo_core::{KoloError, LedgerId, Money, Timestamp};
use sqlx::postgres::{PgRow, Postgres};
use sqlx::{Row, Transaction};
use uuid::Uuid;

use crate::account_state::AccountState;
use crate::store::{account_type_from_text, parse_ledger_id};
use crate::PostgresStore;

#[async_trait]
impl JournalStore for PostgresStore {
    async fn record_entry(
        &self,
        request: NewJournalEntry,
        key: &[u8],
    ) -> Result<JournalEntryV3, KoloError> {
        let deadline = Instant::now() + Duration::from_millis(self.config.retry_deadline_ms);
        let mut last_error = None;
        for attempt in 0..self.config.max_sequence_attempts {
            match self.try_record_entry(&request, key).await {
                Ok(entry) => return Ok(entry),
                Err(error) if is_reference_conflict(&error) => {
                    if let Some(existing) = self.resolve_reference_conflict(&request).await? {
                        return Ok(existing);
                    }
                    return Err(error);
                }
                Err(error) if is_retryable(&error) => {
                    last_error = Some(error);
                    if !self.sleep_with_jitter(attempt, deadline).await {
                        break;
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Err(last_error.unwrap_or_else(|| {
            KoloError::Conflict("sequence allocation lost every retry".to_owned())
        }))
    }
}

impl PostgresStore {
    async fn resolve_reference_conflict(
        &self,
        request: &NewJournalEntry,
    ) -> Result<Option<JournalEntryV3>, KoloError> {
        let Some(existing) = self
            .find_entry_by_reference(
                request.organisation_id,
                &request.reference,
                request.is_reversal,
            )
            .await?
        else {
            return Ok(None);
        };
        if payload_matches(request, &existing) {
            return Ok(Some(existing));
        }
        self.metrics.record_conflict();
        Err(KoloError::Conflict(
            "reference already used with a different payload".to_owned(),
        ))
    }

    async fn sleep_with_jitter(&self, attempt: usize, deadline: Instant) -> bool {
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        self.metrics.record_retry();
        let cap = self
            .config
            .retry_base_ms
            .saturating_mul(1u64 << attempt.min(10))
            .min(self.config.retry_cap_ms);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::from(d.subsec_nanos()))
            .unwrap_or(0);
        let addr_entropy = (&self as *const _ as usize as u64)
            ^ (attempt as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mixed = nanos ^ addr_entropy ^ (nanos >> 7);
        let jitter = if cap > 0 { mixed % (cap + 1) } else { 0 };
        let delay = Duration::from_millis(jitter).min(deadline.saturating_duration_since(now));
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        true
    }

    async fn try_record_entry(
        &self,
        request: &NewJournalEntry,
        key: &[u8],
    ) -> Result<JournalEntryV3, KoloError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| self.map_store_error("record_entry: begin", error))?;
        validate_request(request)?;
        self.lock_chain(&mut tx, request.organisation_id).await?;
        self.set_tenant_local(&mut tx, request.organisation_id)
            .await?;

        let (entry_date, created_at) = entry_timestamps(request)?;
        self.lock_period_shared(&mut tx, request.organisation_id, entry_date)
            .await?;
        self.assert_period_open(&mut tx, request).await?;
        let (sequence_number, previous_hash) =
            self.chain_tail(&mut tx, request.organisation_id).await?;
        let account_ids = account_id_bindings(request);
        let mut accounts = self
            .account_balances(&mut tx, request.organisation_id, None, &account_ids)
            .await?;
        assert_system_accounts_postable(request, &accounts)?;
        let mut book_accounts = self
            .account_balances(
                &mut tx,
                request.organisation_id,
                Some(request.book_id),
                &account_ids,
            )
            .await?;
        // System accounts are shared across tenants, so the chain lock does
        // not cover them. Lock them and re-read: the guard must see everything
        // committed before the lock was granted.
        if accounts.values().any(|state| state.is_system) {
            self.lock_system_accounts(&mut tx, &accounts).await?;
            accounts = self
                .account_balances(&mut tx, request.organisation_id, None, &account_ids)
                .await?;
            book_accounts = self
                .account_balances(
                    &mut tx,
                    request.organisation_id,
                    Some(request.book_id),
                    &account_ids,
                )
                .await?;
        }
        ensure_accounts_exist(request, &accounts)?;

        let balances = accumulate_balances(request, &accounts)?;
        let (after_by_account, guard_annotations) =
            project_balances(request, &balances, &book_accounts)?;
        let lines = build_entry_lines(request, &balances, &after_by_account)?;

        let entry_id = new_ledger_id();
        let mut entry = JournalEntryV3 {
            id: Some(entry_id),
            hash: None,
            sequence_number,
            reference: request.reference.clone(),
            description: request.description.clone(),
            previous_hash,
            source: request.source.clone(),
            is_reversal: request.is_reversal,
            signature_version: SIGNATURE_VERSION.to_owned(),
            organisation_id: request.organisation_id,
            book_id: request.book_id,
            key_id: request.key_id.clone(),
            created_by_user_id: request.created_by_user_id.clone(),
            created_by_user_name: request.created_by_user_name.clone(),
            approved_by_user_id: request.approved_by_user_id.clone(),
            approved_at: request.approved_at.map(truncate_microseconds),
            reversed_entry_id: request.reversed_entry_id,
            reversal_reason: annotated_reversal_reason(request, &guard_annotations),
            correlation_id: request.correlation_id.clone(),
            request_ip: request.request_ip.clone(),
            user_agent: request.user_agent.clone(),
            entry_date,
            created_at,
            lines,
            metadata: request.metadata.clone(),
        };
        let hash = compute_entry_hash_v3(&entry, key);
        entry.hash = Some(hash.clone());
        if request.check_balance {
            assert_sufficient_balance(request, &accounts, &book_accounts)?;
        }
        self.persist_entry(&mut tx, entry_id, &entry, &hash).await?;

        tx.commit()
            .await
            .map_err(|error| self.map_journal_error(error))?;
        Ok(entry)
    }

    async fn lock_period_shared(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        organisation_id: Option<LedgerId>,
        entry_date: Timestamp,
    ) -> Result<(), KoloError> {
        let (year, month) = entry_date.year_month_utc();
        let org_key = organisation_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "system".to_owned());
        let lock_key = format!("{org_key}:{year}:{month}");
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1, 0))")
            .bind(lock_key)
            .execute(&mut **tx)
            .await
            .map_err(|error| self.map_journal_error(error))?;
        Ok(())
    }

    async fn assert_period_open(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        request: &NewJournalEntry,
    ) -> Result<(), KoloError> {
        // Closing entries are dated inside the month they close, exactly like
        // C# `FinanceConstants.SourceClosing`, so they must bypass the lock.
        // The exemption is driven by the trusted handler-set kind, never by the
        // caller-supplied `source` string.
        if request.posting_kind == PostingKind::Closing {
            return Ok(());
        }
        let predicate = tenant_predicate("p.\"OrganisationId\"", request.organisation_id, "$1");
        let date_placeholder = if request.organisation_id.is_some() {
            "$2"
        } else {
            "$1"
        };
        // Keep the C# boundary: `PeriodEnd >= entry_date` is inclusive, so an
        // entry exactly at the next month's start still belongs to the closing
        // period.
        let sql = format!(
            "SELECT 1 FROM {schema}.\"AccountingPeriods\" p \
             WHERE {predicate} \
               AND p.\"IsLocked\" \
               AND p.\"PeriodStart\" <= {date_placeholder}::timestamptz \
               AND p.\"PeriodEnd\" >= {date_placeholder}::timestamptz \
             LIMIT 1",
            schema = self.schema
        );
        let mut query = sqlx::query_scalar::<_, i32>(sql.as_str());
        if let Some(id) = request.organisation_id {
            query = query.bind(id.to_string());
        }
        let locked = query
            .bind(request.entry_date.format_dotnet_o())
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| self.map_journal_error(error))?
            .is_some();
        if locked {
            return Err(KoloError::PeriodLocked(format!(
                "accounting period for {} is locked",
                request.entry_date.format_dotnet_o()
            )));
        }
        Ok(())
    }

    /// Read the tenant's chain tail in one indexed pass.
    ///
    /// Returns the next sequence number and the hash it must link to. An
    /// empty chain starts at `1` with the genesis hash.
    async fn chain_tail(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        organisation_id: Option<LedgerId>,
    ) -> Result<(i64, String), KoloError> {
        // C# `EntrySequenceResolver.GetChainTailAsync` applies no organisation
        // filter when the resolved organisation is null: the legacy chain spans
        // every entry, including tenant-attributed rows written later. Applying
        // `OrganisationId IS NULL` here would ignore a higher tenant sequence and
        // hand out a already-used number.
        let (predicate, bind_org) = match organisation_id {
            Some(_) => (
                tenant_predicate("e.\"OrganisationId\"", organisation_id, "$1"),
                true,
            ),
            None => ("TRUE".to_owned(), false),
        };
        let sql = format!(
            "SELECT e.\"SequenceNumber\", e.\"Hash\" \
             FROM {schema}.\"JournalEntries\" e \
             WHERE {predicate} \
             ORDER BY e.\"SequenceNumber\" DESC LIMIT 1",
            schema = self.schema
        );
        let mut query = sqlx::query_as::<_, (i64, String)>(sql.as_str());
        if bind_org {
            if let Some(id) = organisation_id {
                query = query.bind(id.to_string());
            }
        }
        let tail = query
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| self.map_journal_error(error))?;
        Ok(match tail {
            Some((sequence_number, hash)) => (sequence_number + 1, hash),
            None => (1, GENESIS_HASH.to_owned()),
        })
    }

    async fn account_balances(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        organisation_id: Option<LedgerId>,
        book_id: Option<LedgerId>,
        account_ids: &[String],
    ) -> Result<HashMap<LedgerId, AccountState>, KoloError> {
        let sql = format!(
            "SELECT a.\"Id\"::text, a.\"Type\", \
                    COALESCE(SUM(CASE WHEN l.\"EntryType\" = 'Debit' THEN l.\"Amount\" ELSE 0 END), 0)::numeric(20,8)::text, \
                    COALESCE(SUM(CASE WHEN l.\"EntryType\" = 'Credit' THEN l.\"Amount\" ELSE 0 END), 0)::numeric(20,8)::text, \
                    a.\"AllowNegativeBalance\", a.\"AllowContraNormalPosting\", a.\"MinimumBalance\"::text, \
                    a.\"Code\", a.\"IsSystem\", a.\"Currency\", \
                    a.\"MaximumBalance\"::text, a.\"MinimumTransactionAmount\"::text, \
                    a.\"MaximumTransactionAmount\"::text, a.\"AllowedPostingSides\" \
             FROM {schema}.\"Accounts\" a \
             LEFT JOIN ( \
                 SELECT l.\"AccountId\", l.\"EntryType\", l.\"Amount\" \
                 FROM {schema}.\"JournalLines\" l \
                 JOIN {schema}.\"JournalEntries\" e ON e.\"Id\" = l.\"JournalEntryId\" \
                 WHERE e.\"OrganisationId\" IS NOT DISTINCT FROM $1::uuid \
                   AND ($3::uuid IS NULL OR e.\"BookId\" = $3::uuid) \
             ) l ON l.\"AccountId\" = a.\"Id\" \
             WHERE a.\"Id\" = ANY($2::uuid[]) \
               AND ($1::uuid IS NULL \
                    OR a.\"OrganisationId\" IS NOT DISTINCT FROM $1::uuid \
                    OR a.\"IsSystem\") \
             GROUP BY a.\"Id\", a.\"Type\", a.\"AllowNegativeBalance\", \
                      a.\"AllowContraNormalPosting\", a.\"MinimumBalance\", a.\"Code\", a.\"IsSystem\", \
                      a.\"Currency\", a.\"MaximumBalance\", a.\"MinimumTransactionAmount\", \
                      a.\"MaximumTransactionAmount\", a.\"AllowedPostingSides\"",
            schema = self.schema
        );
        let rows = sqlx::query(sql.as_str())
            .bind(organisation_id.map(|id| id.to_string()))
            .bind(account_ids.to_vec())
            .bind(book_id.map(|id| id.to_string()))
            .fetch_all(&mut **tx)
            .await
            .map_err(|error| self.map_journal_error(error))?;

        rows.into_iter()
            .map(|row| account_state_from_row(&row))
            .collect()
    }

    async fn find_entry_by_reference(
        &self,
        organisation_id: Option<LedgerId>,
        reference: &str,
        include_reversals: bool,
    ) -> Result<Option<JournalEntryV3>, KoloError> {
        let mut builder = sqlx::QueryBuilder::<Postgres>::new(self.entry_select());
        // C# `FindEntryByReferenceAsync` only resolves a *posting*: a reference
        // that appears solely on a reversal is not an idempotent replay, so the
        // try-record path returns null instead of the reversal.
        builder
            .push(" AND e.\"OrganisationId\" IS NOT DISTINCT FROM ")
            .push_bind(organisation_id.map(|id| id.to_string()))
            .push("::uuid AND e.\"Reference\" = ")
            .push_bind(reference.to_owned());
        // A posting reference that appears only on a reversal is not a replay
        // (C# S12-B04). A reversal must still find its own prior reversal, or
        // the second reverse_entry would hit the one-reversal unique index.
        if !include_reversals {
            builder.push(" AND e.\"IsReversal\" = false");
        }
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let row = crate::rls_exec!(self, tx, builder.build(), fetch_optional)
            .map_err(|error| self.map_journal_error(error))?;
        let Some(row) = row else {
            self.commit_if_rls(tx).await?;
            return Ok(None);
        };
        let id: String = row.get(0);
        let mut lines = self
            .lines_by_entry_scoped(tx.as_mut(), std::slice::from_ref(&id))
            .await?;
        self.commit_if_rls(tx).await?;
        crate::reads::entry_from_row(&row, lines.remove(&id).unwrap_or_default()).map(Some)
    }

    async fn persist_entry(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        entry_id: LedgerId,
        entry: &JournalEntryV3,
        hash: &str,
    ) -> Result<(), KoloError> {
        self.insert_entry(tx, entry_id, entry, hash).await?;
        for line in &entry.lines {
            self.insert_line(tx, entry_id, line).await?;
        }
        Ok(())
    }

    async fn insert_entry(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        entry_id: LedgerId,
        entry: &JournalEntryV3,
        hash: &str,
    ) -> Result<(), KoloError> {
        let sql = format!(
            "INSERT INTO {schema}.\"JournalEntries\" \
             (\"Id\",\"EntryDate\",\"Reference\",\"Description\",\"SequenceNumber\",\"PreviousHash\",\
              \"Hash\",\"SignatureVersion\",\"IsReversal\",\"BookId\",\"OrganisationId\",\"KeyId\",\
              \"CreatedByUserId\",\"CreatedByUserName\",\"CorrelationId\",\"RequestIp\",\"UserAgent\",\
              \"Metadata\",\"CreatedAt\",\"ApprovedByUserId\",\"ApprovedAt\",\"Source\",\
              \"ReversedEntryId\",\"ReversalReason\") \
             VALUES ($1::uuid,$2::timestamptz,$3,$4,$5::bigint,$6,$7,$8,$22::bool,$9::uuid,$10::uuid,$11,\
                     $12,$13,$14,$15,$16,$17::jsonb,$18::timestamptz,$19,$20::timestamptz,$21,\
                     $23::uuid,$24)",
            schema = self.schema
        );
        let metadata = entry
            .metadata
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        sqlx::query(sql.as_str())
            .bind(entry_id.to_string())
            .bind(entry.entry_date.format_dotnet_o())
            .bind(&entry.reference)
            .bind(&entry.description)
            .bind(entry.sequence_number)
            .bind(&entry.previous_hash)
            .bind(hash)
            .bind(&entry.signature_version)
            .bind(entry.book_id.to_string())
            .bind(entry.organisation_id.map(|id| id.to_string()))
            .bind(&entry.key_id)
            .bind(&entry.created_by_user_id)
            .bind(&entry.created_by_user_name)
            .bind(&entry.correlation_id)
            .bind(&entry.request_ip)
            .bind(&entry.user_agent)
            .bind(metadata)
            .bind(entry.created_at.format_dotnet_o())
            .bind(&entry.approved_by_user_id)
            .bind(entry.approved_at.map(|ts| ts.format_dotnet_o()))
            .bind(&entry.source)
            .bind(entry.reversed_entry_id.is_some())
            .bind(entry.reversed_entry_id.map(|id| id.to_string()))
            .bind(&entry.reversal_reason)
            .execute(&mut **tx)
            .await
            .map_err(|error| self.map_journal_error(error))?;
        Ok(())
    }

    async fn insert_line(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        entry_id: LedgerId,
        line: &JournalLineV3,
    ) -> Result<(), KoloError> {
        let sql = format!(
            "INSERT INTO {schema}.\"JournalLines\" \
             (\"Id\",\"JournalEntryId\",\"AccountId\",\"Amount\",\"EntryType\",\"Currency\",\
              \"Description\",\"CreatedByUserId\",\"BalanceBefore\",\"BalanceAfter\",\"MetadataJson\") \
             VALUES ($1::uuid,$2::uuid,$3::uuid,$4::numeric,$5,$6,$7,$8,$9::numeric,$10::numeric,$11::jsonb)",
            schema = self.schema
        );
        sqlx::query(sql.as_str())
            .bind(line.id.to_string())
            .bind(entry_id.to_string())
            .bind(line.account_id.to_string())
            .bind(line.amount.format_f8())
            .bind(if line.is_debit { "Debit" } else { "Credit" })
            .bind(&line.currency)
            .bind(&line.description)
            .bind(&line.created_by_user_id)
            .bind(line.balance_before.format_f8())
            .bind(line.balance_after.format_f8())
            .bind(&line.metadata_json)
            .execute(&mut **tx)
            .await
            .map_err(|error| self.map_journal_error(error))?;
        Ok(())
    }
}

impl PostgresStore {
    /// Serialize writers on one tenant's hash chain for the whole transaction.
    ///
    /// The lock is transaction-scoped, keyed on the tenant, and database-wide,
    /// so different tenants write in parallel and multiple service instances
    /// still see one chain. The `(OrganisationId, SequenceNumber)` unique
    /// index remains the backstop for a lock that is somehow bypassed.
    pub(crate) async fn lock_chain(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        organisation_id: Option<LedgerId>,
    ) -> Result<(), KoloError> {
        let key = organisation_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "system".to_owned());
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("chain:{key}"))
            .execute(&mut **tx)
            .await
            .map_err(|error| self.map_journal_error(error))?;
        Ok(())
    }

    /// Serialize writers that touch a shared system account.
    ///
    /// Normal accounts belong to one tenant and are covered by the chain
    /// lock. `OrganisationId IS NULL` accounts are shared, so two tenants can
    /// otherwise read the same balance and both pass the guards. Keys are
    /// acquired in sorted order to rule out lock-order cycles.
    async fn lock_system_accounts(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        accounts: &HashMap<LedgerId, AccountState>,
    ) -> Result<(), KoloError> {
        let mut account_ids: Vec<String> = accounts
            .iter()
            .filter(|(_, state)| state.is_system)
            .map(|(account_id, _)| account_id.to_string())
            .collect();
        account_ids.sort();
        for account_id in account_ids {
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
                .bind(format!("account:{account_id}"))
                .execute(&mut **tx)
                .await
                .map_err(|error| self.map_journal_error(error))?;
        }
        Ok(())
    }
}

/// Map one authoritative balance row into the account projection.
fn account_state_from_row(row: &PgRow) -> Result<(LedgerId, AccountState), KoloError> {
    let account_id = parse_ledger_id(row.get::<String, _>(0).as_str())?;
    let account_type = account_type_from_text(&row.get::<String, _>(1))
        .ok_or_else(|| KoloError::Store("unknown account type".to_owned()))?;
    let debits = Money::parse(row.get::<String, _>(2).as_str())?;
    let credits = Money::parse(row.get::<String, _>(3).as_str())?;
    let natural = match account_type {
        AccountType::Asset | AccountType::Expense => debits.checked_sub(credits)?,
        AccountType::Liability | AccountType::Equity | AccountType::Revenue => {
            credits.checked_sub(debits)?
        }
    };
    let state = AccountState {
        account_type,
        balance: round_money(natural),
        allow_negative_balance: row.get(4),
        allow_contra_normal_posting: row.get(5),
        minimum_balance: parse_optional_money(row.get::<Option<String>, _>(6))?,
        code: row.get(7),
        is_system: row.get(8),
        currency: row.get(9),
        maximum_balance: parse_optional_money(row.get::<Option<String>, _>(10))?,
        minimum_transaction_amount: parse_optional_money(row.get::<Option<String>, _>(11))?,
        maximum_transaction_amount: parse_optional_money(row.get::<Option<String>, _>(12))?,
        allowed_posting_sides: AccountPostingSides::from_db_str(&row.get::<String, _>(13))
            .ok_or_else(|| KoloError::Store("unknown allowed posting sides".to_owned()))?,
    };
    Ok((account_id, state))
}

fn parse_optional_money(value: Option<String>) -> Result<Option<Money>, KoloError> {
    match value {
        Some(value) => Ok(Some(Money::parse(&value)?)),
        None => Ok(None),
    }
}

/// Truncate both stamps to PostgreSQL's microsecond precision and enforce the
/// column check in Rust, exactly where the original write path did.
fn entry_timestamps(request: &NewJournalEntry) -> Result<(Timestamp, Timestamp), KoloError> {
    let entry_date = truncate_microseconds(request.entry_date);
    let created_at = truncate_microseconds(request.created_at);
    if entry_date > created_at {
        return Err(KoloError::Validation(
            "entry_date must be <= created_at".to_owned(),
        ));
    }
    Ok((entry_date, created_at))
}

/// Distinct account ids in deterministic order for the `uuid[]` binds.
fn account_id_bindings(request: &NewJournalEntry) -> Vec<String> {
    request
        .lines
        .iter()
        .map(|line| line.account_id.to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn ensure_accounts_exist(
    request: &NewJournalEntry,
    accounts: &HashMap<LedgerId, AccountState>,
) -> Result<(), KoloError> {
    let mut missing: Vec<String> = request
        .lines
        .iter()
        .filter(|line| !accounts.contains_key(&line.account_id))
        .map(|line| line.account_id.to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        return Err(KoloError::NotFound(format!(
            "Accounts not found: {}. Create them before recording transactions.",
            missing.join(", ")
        )));
    }
    Ok(())
}

/// Sum signed line amounts per account, seeded with the authoritative balance.
fn accumulate_balances(
    request: &NewJournalEntry,
    accounts: &HashMap<LedgerId, AccountState>,
) -> Result<HashMap<LedgerId, (AccountState, Money, Money)>, KoloError> {
    let mut balances = HashMap::new();
    for line in &request.lines {
        let state = accounts.get(&line.account_id).cloned().ok_or_else(|| {
            KoloError::Store(
                "account disappeared between the pre-check and the projection".to_owned(),
            )
        })?;
        let totals = balances.entry(line.account_id).or_insert((
            state.clone(),
            state.balance,
            Money::from_units(0, 8),
        ));
        let signed = if line.is_debit {
            line.amount
        } else {
            line.amount.negate()?
        };
        totals.2 = totals.2.checked_add(signed)?;
    }
    Ok(balances)
}

/// Project each touched account forward and run the posting guards.
#[allow(clippy::type_complexity)]
fn project_balances(
    request: &NewJournalEntry,
    balances: &HashMap<LedgerId, (AccountState, Money, Money)>,
    book_accounts: &HashMap<LedgerId, AccountState>,
) -> Result<(HashMap<LedgerId, (Money, Money)>, Vec<String>), KoloError> {
    let mut after_by_account = HashMap::new();
    let mut annotations: Vec<(LedgerId, String)> = Vec::new();
    for (account_id, (state, before, signed_net)) in balances {
        assert_line_policies(request, *account_id, state)?;
        let net_change = natural_balance(state.account_type, *signed_net)?;
        let after = before
            .checked_add(net_change)?
            .round_to(Money::DEFAULT_SCALE)?;
        let before = round_money(*before);
        // Guards evaluate the entry's own book: funds held in another book must
        // not authorise a posting that would overdraw this one. The before/after
        // figures recorded on the line stay aggregate, so audit recomputation
        // still only needs the tenant-wide history.
        let guard_state = book_accounts.get(account_id).unwrap_or(state);
        let guard_after = guard_state
            .balance
            .checked_add(net_change)?
            .round_to(Money::DEFAULT_SCALE)?;
        if let Some(annotation) = assert_posting_guards(
            request,
            *account_id,
            state,
            guard_state,
            net_change,
            guard_after,
        )? {
            annotations.push((*account_id, annotation));
        }
        after_by_account.insert(*account_id, (before, after));
    }
    // C# orders annotations by account id: the text is hashed into the
    // reversal reason, so the same posting must always produce the same bytes.
    annotations.sort_by(|left, right| left.0.compare_dotnet(&right.0));
    Ok((
        after_by_account,
        annotations.into_iter().map(|(_, text)| text).collect(),
    ))
}

/// Per-line new-policy checks for one touched account.
///
/// Sides and absolute line amounts are book-independent. Closing and reversal
/// entries are exempt from every new policy; existing guards still run for
/// them unchanged.
fn assert_line_policies(
    request: &NewJournalEntry,
    account_id: LedgerId,
    state: &AccountState,
) -> Result<(), KoloError> {
    if request.posting_kind != PostingKind::Standard {
        return Ok(());
    }
    for (index, line) in request
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.account_id == account_id)
    {
        let line_number = index + 1;
        assert_line_currency(state, line, line_number)?;
        if !state.allowed_posting_sides.permits(line.is_debit) {
            let side = if line.is_debit { "Debit" } else { "Credit" };
            return Err(KoloError::Validation(format!(
                "account {} does not permit {side} postings (allowed: {})",
                state.code,
                state.allowed_posting_sides.as_db_str()
            )));
        }
        let amount = line.amount.round_to(Money::DEFAULT_SCALE)?;
        assert_line_floor(state, amount, line_number)?;
        assert_line_ceiling(state, amount, line_number)?;
    }
    Ok(())
}

fn assert_line_currency(
    state: &AccountState,
    line: &NewJournalLine,
    line_number: usize,
) -> Result<(), KoloError> {
    if line.currency != state.currency {
        return Err(KoloError::Validation(format!(
            "line {line_number} currency {} does not match account {} currency {}",
            line.currency, state.code, state.currency
        )));
    }
    Ok(())
}

fn assert_line_floor(
    state: &AccountState,
    amount: Money,
    line_number: usize,
) -> Result<(), KoloError> {
    if let Some(floor) = state.minimum_transaction_amount {
        // Scale-safe comparison: `Money` derives `Ord` on raw units.
        if amount.checked_sub(floor)?.units() < 0 {
            return Err(KoloError::Validation(format!(
                "line {line_number} amount {} is below the minimum transaction amount for account {}: floor {}",
                amount.format_f8(),
                state.code,
                floor.format_f8()
            )));
        }
    }
    Ok(())
}

fn assert_line_ceiling(
    state: &AccountState,
    amount: Money,
    line_number: usize,
) -> Result<(), KoloError> {
    if let Some(ceiling) = state.maximum_transaction_amount {
        if ceiling.checked_sub(amount)?.units() < 0 {
            return Err(KoloError::Validation(format!(
                "line {line_number} amount {} exceeds the maximum transaction amount for account {}: ceiling {}",
                amount.format_f8(),
                state.code,
                ceiling.format_f8()
            )));
        }
    }
    Ok(())
}

/// C# `BalanceGuard` parity: contra-normal, negative and floor checks.
fn assert_posting_guards(
    request: &NewJournalEntry,
    account_id: LedgerId,
    state: &AccountState,
    guard_state: &AccountState,
    net_change: Money,
    guard_after: Money,
) -> Result<Option<String>, KoloError> {
    // C# `BalanceGuard.CheckContraNormal`: a shared system account is never
    // moved against its normal direction, on the forward or the reversal path.
    // A per-account opt-in is the only exemption; closing revenue/expense
    // entries still depend on ordinary accounts being warned, not refused.
    if net_change.units() < 0 && !state.allow_contra_normal_posting && state.is_system {
        return Err(KoloError::Validation(format!(
            "account {account_id} does not permit contra-normal posting"
        )));
    }
    if guard_after.units() < 0
        && !guard_state.allow_negative_balance
        && !guard_state.allow_contra_normal_posting
    {
        // C# `BalanceGuard.CheckNonNegative`: the forward posting is strict;
        // the reversal path defaults to warn-and-annotate (0.2.0 behaviour) and
        // only becomes strict when the host sets
        // `ReversalEnforcesNonNegativeBalance`.
        if request.is_reversal && !request.enforce_non_negative_reversal {
            log::warn!(
                "Posting would drive account {account_id} ({:?}) negative: before={}, change={}, \
                 after={}. Allowing it because the balance guard is in warn-and-annotate mode; \
                 the resulting balance is recorded on the entry.",
                state.account_type,
                format_guard_balance(guard_state.balance),
                format_guard_balance(net_change),
                format_guard_balance(guard_after),
            );
            return Ok(Some(format!(
                "account {account_id} ({:?}) would be {}",
                state.account_type,
                format_guard_balance(guard_after)
            )));
        }
        return Err(KoloError::Validation(format!(
            "posting would make account {account_id} negative in book {}",
            request.book_id
        )));
    }
    if let (true, Some(floor)) = (
        guard_state.allow_contra_normal_posting,
        guard_state.minimum_balance,
    ) {
        if guard_after < floor {
            return Err(KoloError::Validation(format!(
                "posting would breach the minimum balance for account {account_id}: \
                         projected {}, floor {}",
                guard_after.format_f8(),
                floor.format_f8()
            )));
        }
    }
    if request.posting_kind == PostingKind::Standard {
        if let Some(ceiling) = guard_state.maximum_balance {
            // Book-scoped, like the floor: funds in another book must not
            // authorise a posting that breaches this book's ceiling.
            if ceiling.checked_sub(guard_after)?.units() < 0 {
                return Err(KoloError::Validation(format!(
                    "posting would exceed the maximum balance for account {}: \
                     projected {}, ceiling {}",
                    state.code,
                    guard_after.format_f8(),
                    ceiling.format_f8()
                )));
            }
        }
    }
    Ok(None)
}

/// C# `CheckSufficientBalanceAsync`: every debit account that has not opted
/// into contra-normal postings must already hold the debit it is being charged.
///
/// Ordering is deterministic and matches the oracle: per-line/account policies
/// (`assert_line_policies`, `assert_posting_guards`) run while the projection is
/// built, the v3 hash is computed over the assembled entry, then this guard
/// runs, and only then is anything inserted. A rejection therefore leaves zero
/// rows in the transaction. Accounts are visited in first-appearance order of
/// their debit lines, exactly like C# `Distinct()`, and the summed debit amount
/// is compared with the pre-entry funding balance.
fn assert_sufficient_balance(
    request: &NewJournalEntry,
    accounts: &HashMap<LedgerId, AccountState>,
    book_accounts: &HashMap<LedgerId, AccountState>,
) -> Result<(), KoloError> {
    let mut seen = BTreeSet::new();
    for line in request.lines.iter().filter(|line| line.is_debit) {
        if !seen.insert(line.account_id) {
            continue;
        }
        let Some(state) = accounts.get(&line.account_id) else {
            continue;
        };
        // C# `Account.AllowContraNormalPosting` is the only exemption: the
        // opt-in exists to let the balance cross zero, so requiring the debit to
        // be funded from a positive balance would block those postings.
        if state.allow_contra_normal_posting {
            continue;
        }
        let debit_amount = debit_total(request, line.account_id)?;
        // Book-scoped checks read this book's balance; the aggregate (pre-0.2.1)
        // mode reads the balance across every book.
        let funding_state = if request.book_scoped_balance_checks {
            book_accounts.get(&line.account_id).unwrap_or(state)
        } else {
            state
        };
        let balance = funding_state.balance;
        if balance < debit_amount {
            return Err(KoloError::Validation(format!(
                "Account {} has insufficient balance. Current: {}, Required: {}",
                line.account_id,
                format_guard_balance(balance),
                format_guard_balance(debit_amount)
            )));
        }
    }
    Ok(())
}

/// Sum the debit lines for one account in this entry, on the storage scale.
fn debit_total(request: &NewJournalEntry, account_id: LedgerId) -> Result<Money, KoloError> {
    let mut total = Money::from_units(0, Money::DEFAULT_SCALE);
    for line in request
        .lines
        .iter()
        .filter(|line| line.is_debit && line.account_id == account_id)
    {
        total = total.checked_add(line.amount)?;
    }
    total.round_to(Money::DEFAULT_SCALE)
}

/// Append the C# `reversal-guard` annotation to the caller's reason, capped at
/// `MaxReversalReasonLength` (500) by characters so a multi-byte reason cannot
/// split mid-code-point.
fn annotated_reversal_reason(request: &NewJournalEntry, annotations: &[String]) -> Option<String> {
    if annotations.is_empty() {
        return request.reversal_reason.clone();
    }
    let reason = request.reversal_reason.as_deref().unwrap_or_default();
    let annotated = format!("{reason} [reversal-guard: {}]", annotations.join("; "));
    Some(annotated.chars().take(500).collect())
}

/// C# `decimal.ToString("0.########")`: at most eight fractional digits with
/// trailing zeros removed. Used only in guard messages, never in the preimage.
fn format_guard_balance(value: Money) -> String {
    let text = value.format_f8();
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn build_entry_lines(
    request: &NewJournalEntry,
    balances: &HashMap<LedgerId, (AccountState, Money, Money)>,
    after_by_account: &HashMap<LedgerId, (Money, Money)>,
) -> Result<Vec<JournalLineV3>, KoloError> {
    let mut lines = Vec::with_capacity(request.lines.len());
    for line in &request.lines {
        let (before, after) = after_by_account
            .get(&line.account_id)
            .copied()
            .ok_or_else(|| KoloError::Store("missing computed balance".to_owned()))?;
        lines.push(JournalLineV3 {
            id: new_ledger_id(),
            account_id: line.account_id,
            amount: line.amount.round_to(Money::DEFAULT_SCALE)?,
            is_debit: line.is_debit,
            currency: line.currency.clone(),
            balance_before: before,
            balance_after: after,
            description: line.description.clone(),
            created_by_user_id: Some(request.created_by_user_id.clone()),
            metadata_json: line.metadata_json.clone(),
            account_type: Some(balances[&line.account_id].0.account_type),
        });
    }
    Ok(lines)
}

/// Mirrors C# `ValidateEntryCommand.EnsureSystemAccountPostingAllowed`: a
/// system account is a chart-of-accounts header shared by every organisation,
/// so a posting that touches one is refused unless the host opted in. Reversals
/// carry `allow_system_accounts = true` because a correction must always be
/// possible for an entry that was accepted earlier.
fn assert_system_accounts_postable(
    request: &NewJournalEntry,
    accounts: &HashMap<LedgerId, AccountState>,
) -> Result<(), KoloError> {
    if request.allow_system_accounts {
        return Ok(());
    }
    let mut blocked: Vec<&str> = accounts
        .values()
        .filter(|state| state.is_system)
        .map(|state| state.code.as_str())
        .collect();
    blocked.sort_unstable();
    blocked.dedup();
    if blocked.is_empty() {
        return Ok(());
    }
    Err(KoloError::Validation(format!(
        "journal entries cannot be posted to system account(s) {}. System accounts are \
         chart-of-accounts headers shared by every organisation; post to an organisation-owned \
         child account instead, or set allow_system_account_posting = true to accept the \
         shared-account posting.",
        blocked.join(", ")
    )))
}

fn validate_request(request: &NewJournalEntry) -> Result<(), KoloError> {
    if request.lines.len() < 2 {
        return Err(KoloError::Validation(
            "a journal entry needs at least two lines".to_owned(),
        ));
    }
    let mut debits = Money::from_units(0, Money::DEFAULT_SCALE);
    let mut credits = Money::from_units(0, Money::DEFAULT_SCALE);
    for line in &request.lines {
        if line.amount.scale() > Money::DEFAULT_SCALE {
            return Err(KoloError::Validation(
                "amount must have at most 8 decimal places".to_owned(),
            ));
        }
        if line.amount.is_zero() || line.amount.units() < 0 {
            return Err(KoloError::Validation("amount must be positive".to_owned()));
        }
        if line.is_debit {
            debits = debits.checked_add(line.amount)?;
        } else {
            credits = credits.checked_add(line.amount)?;
        }
    }
    if debits != credits {
        return Err(KoloError::Validation(
            "journal entry is not balanced: total debits must equal total credits".to_owned(),
        ));
    }
    Ok(())
}

fn new_ledger_id() -> LedgerId {
    LedgerId::parse_dotnet_str(&Uuid::now_v7().to_string()).expect("uuid text is a valid GUID")
}

fn truncate_microseconds(value: Timestamp) -> Timestamp {
    Timestamp::from_unix_nanos(value.unix_nanos / 1_000 * 1_000)
}

fn round_money(value: Money) -> Money {
    value.round_to(Money::DEFAULT_SCALE).unwrap_or(value)
}

fn payload_matches(request: &NewJournalEntry, existing: &JournalEntryV3) -> bool {
    let both_defaulted_date = truncate_microseconds(request.entry_date)
        == truncate_microseconds(request.created_at)
        && truncate_microseconds(existing.entry_date) == truncate_microseconds(existing.created_at);
    let same_entry_date = (request.is_reversal && existing.is_reversal)
        || both_defaulted_date
        || truncate_microseconds(request.entry_date) == truncate_microseconds(existing.entry_date);
    if request.organisation_id != existing.organisation_id
        || request.book_id != existing.book_id
        || !same_entry_date
        || request.description != existing.description
        || request.source != existing.source
        || request.created_by_user_id != existing.created_by_user_id
        || request.correlation_id != existing.correlation_id
        || request.is_reversal != existing.is_reversal
        || request.reversed_entry_id != existing.reversed_entry_id
        || request.reversal_reason != existing.reversal_reason
        || canonical_metadata(&request.metadata) != canonical_metadata(&existing.metadata)
    {
        return false;
    }
    canonical_request_lines(request) == canonical_entry_lines(existing)
}

fn canonical_metadata(
    metadata: &Option<BTreeMap<String, String>>,
) -> Option<&BTreeMap<String, String>> {
    metadata.as_ref().filter(|map| !map.is_empty())
}

fn canonical_request_lines(
    request: &NewJournalEntry,
) -> Vec<(String, bool, String, String, Option<String>)> {
    let mut lines: Vec<_> = request
        .lines
        .iter()
        .map(|l| {
            (
                l.account_id.to_string(),
                l.is_debit,
                round_money(l.amount).format_f8(),
                l.currency.clone(),
                l.description.clone(),
            )
        })
        .collect();
    lines.sort();
    lines
}

fn canonical_entry_lines(
    entry: &JournalEntryV3,
) -> Vec<(String, bool, String, String, Option<String>)> {
    let mut lines: Vec<_> = entry
        .lines
        .iter()
        .map(|l| {
            (
                l.account_id.to_string(),
                l.is_debit,
                round_money(l.amount).format_f8(),
                l.currency.clone(),
                l.description.clone(),
            )
        })
        .collect();
    lines.sort();
    lines
}

fn is_retryable(error: &KoloError) -> bool {
    matches!(error, KoloError::Conflict(message)
        if message != "reference conflict"
            && message != "reference already used with a different payload"
            && message != "reversal conflict")
}

fn is_reference_conflict(error: &KoloError) -> bool {
    matches!(error, KoloError::Conflict(message)
        if message == "reference conflict" || message == "reversal conflict")
}

impl PostgresStore {
    pub(crate) fn map_journal_error(&self, error: sqlx::Error) -> KoloError {
        let mapped = map_write_error(error);
        match &mapped {
            KoloError::Timeout(_) => self.metrics.record_timeout(),
            KoloError::Conflict(msg) if msg == "deadlock retry" => self.metrics.record_deadlock(),
            _ => {}
        }
        mapped
    }
}

/// Indexable predicate for a nullable `OrganisationId` column.
///
/// `IS NOT DISTINCT FROM` is null-safe but stops Postgres using a btree
/// prefix as an index condition: `next_sequence` then scans every tenant's
/// range, and under `SERIALIZABLE` takes predicate locks across all of them.
/// That turns independent tenants into SSI conflicts. A plain equality (or
/// `IS NULL` for the system band) keeps the per-tenant index range and its
/// locks per tenant.
fn tenant_predicate(column: &str, organisation_id: Option<LedgerId>, placeholder: &str) -> String {
    if organisation_id.is_some() {
        format!("{column} = {placeholder}::uuid")
    } else {
        format!("{column} IS NULL")
    }
}

fn map_write_error(error: sqlx::Error) -> KoloError {
    if let sqlx::Error::Database(database) = &error {
        match database.code().as_deref() {
            Some("23505") => {
                let constraint = database.constraint().unwrap_or_default();
                if constraint.contains("ux_journal_reversal_once") {
                    // One reversal per original: retrying can never succeed, so
                    // surface it as a terminal conflict instead of burning the
                    // sequence retry budget (C# does not retry this violation).
                    return KoloError::Conflict("reversal conflict".to_owned());
                }
                if constraint.contains("Reference") {
                    return KoloError::Conflict("reference conflict".to_owned());
                }
                return KoloError::Conflict("sequence conflict".to_owned());
            }
            Some("40001") => return KoloError::Conflict("serialization retry".to_owned()),
            Some("40P01") => return KoloError::Conflict("deadlock retry".to_owned()),
            Some("57014") => {
                return KoloError::Timeout("journal write: statement timeout".to_owned())
            }
            Some("55P03") => return KoloError::Timeout("journal write: lock timeout".to_owned()),
            _ => {}
        }
    }
    if matches!(error, sqlx::Error::PoolTimedOut) {
        return KoloError::Timeout("journal write: pool acquire timed out".to_owned());
    }
    KoloError::Store(format!("journal write: {error}"))
}

#[cfg(test)]
mod tests;
