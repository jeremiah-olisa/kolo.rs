//! The [`PostgresStore`] type, its connection lifecycle, the account CRUD
//! port impl and the shared id/type codecs.

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kolo_core::ports::{AccountPolicyUpdate, KoloStore};
use kolo_core::records::{Account, AccountType, NewAccount};
use kolo_core::{KoloError, LedgerId, Money, Timestamp};
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions};
use sqlx::{Connection, Executor};

use crate::constants::{MAX_IDENTIFIER_LEN, RLS_FINANCE_TABLES};
use crate::env::load_postgres_config;
use crate::postgres_config::PostgresConfig;
use crate::store_metrics::StoreMetrics;

/// A PostgreSQL-backed [`KoloStore`].
#[derive(Clone, Debug)]
pub struct PostgresStore {
    pub(crate) pool: PgPool,
    pub(crate) schema: String,
    pub(crate) config: PostgresConfig,
    pub(crate) metrics: Arc<StoreMetrics>,
}

impl PostgresStore {
    /// Connect to PostgreSQL using environment configuration and pin
    /// `search_path` and timeouts on every pooled connection.
    pub async fn connect(database_url: &str, schema: &str) -> Result<Self, KoloError> {
        let config = load_postgres_config()?;
        Self::connect_with_config(database_url, schema, config).await
    }

    /// Connect to PostgreSQL with explicit [`PostgresConfig`].
    pub async fn connect_with_config(
        database_url: &str,
        schema: &str,
        config: PostgresConfig,
    ) -> Result<Self, KoloError> {
        validate_schema(schema)?;
        config.validate()?;

        let session_setup = format!(
            "SET search_path TO {schema}, public; \
             SET statement_timeout = '{stmt}ms'; \
             SET lock_timeout = '{lock}ms'; \
             SET idle_in_transaction_session_timeout = '{idle}ms';",
            stmt = config.statement_timeout_ms,
            lock = config.lock_timeout_ms,
            idle = config.idle_in_transaction_timeout_ms,
        );
        let connect_options = PgConnectOptions::from_str(database_url)
            .map_err(|error| KoloError::Config(format!("invalid database URL: {error}")))?
            .statement_cache_capacity(config.effective_statement_cache_capacity());
        let mut options = PgPoolOptions::new()
            .max_connections(config.max_connections)
            .min_connections(config.min_connections)
            .acquire_timeout(Duration::from_millis(config.acquire_timeout_ms))
            .idle_timeout(Duration::from_millis(config.idle_timeout_ms))
            .max_lifetime(Duration::from_millis(config.max_lifetime_ms));

        // PgBouncer transaction pooling cannot keep a named statement on the
        // same server connection, and a session-level `SET` leaks into the next
        // client. In that mode every statement is unnamed and every table is
        // schema-qualified, so `search_path` is not needed either. Timeouts are
        // set on the database role (see docs/DATABASE.md).
        if !config.pgbouncer {
            options = options.after_connect(move |connection, _metadata| {
                let session_setup = session_setup.clone();
                Box::pin(async move {
                    connection.execute(session_setup.as_str()).await?;
                    Ok(())
                })
            });
        }

        // Verify RLS mode on a standalone connection so a tight request-path
        // `acquire_timeout_ms` (e.g. 150ms in pool-exhaustion tests) never
        // breaks boot-time verification.
        verify_rls_mode(database_url, schema, config.rls_enabled).await?;

        // The pool is lazy: `verify_rls_mode` has already opened and closed a
        // standalone connection, so boot has proved the URL and schema. An
        // eager pool connect here added a second connection and made boot
        // sensitive to a short acquire timeout.
        let pool = options.connect_lazy_with(connect_options);

        Ok(Self {
            pool,
            schema: schema.to_owned(),
            config,
            metrics: Arc::new(StoreMetrics::default()),
        })
    }

    /// The underlying pool, for callers that need to compose transactions.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Operational counters (retries, timeouts, conflicts, deadlocks).
    pub fn metrics(&self) -> &StoreMetrics {
        &self.metrics
    }

    /// Effective store configuration.
    pub fn config(&self) -> &PostgresConfig {
        &self.config
    }

    pub(crate) async fn tenant_tx_if_rls(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<Option<sqlx::Transaction<'_, sqlx::Postgres>>, KoloError> {
        if self.config.rls_enabled {
            Ok(Some(self.begin_tenant_tx(organisation_id).await?))
        } else {
            Ok(None)
        }
    }

    pub(crate) async fn commit_if_rls(
        &self,
        tx: Option<sqlx::Transaction<'_, sqlx::Postgres>>,
    ) -> Result<(), KoloError> {
        if let Some(t) = tx {
            t.commit()
                .await
                .map_err(|error| self.map_store_error("commit_if_rls", error))?;
        }
        Ok(())
    }

    pub(crate) async fn begin_tenant_tx(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, KoloError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| self.map_store_error("begin_tenant_tx", error))?;
        self.set_tenant_local(&mut tx, organisation_id).await?;
        Ok(tx)
    }

    pub(crate) async fn set_tenant_local(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        organisation_id: Option<LedgerId>,
    ) -> Result<(), KoloError> {
        if !self.config.rls_enabled {
            return Ok(());
        }
        let value = organisation_id.map(|id| id.to_string()).unwrap_or_default();
        sqlx::query("SELECT set_config('kolo.organisation_id', $1, true)")
            .bind(value)
            .execute(&mut **tx)
            .await
            .map_err(|error| self.map_store_error("set_tenant_local", error))?;
        Ok(())
    }

    pub(crate) fn map_store_error(&self, context: &str, error: sqlx::Error) -> KoloError {
        match &error {
            sqlx::Error::PoolTimedOut => {
                self.metrics.record_timeout();
                KoloError::Timeout(format!("{context}: pool acquire timed out"))
            }
            sqlx::Error::Database(db) => match db.code().as_deref() {
                Some("57014") => {
                    self.metrics.record_timeout();
                    KoloError::Timeout(format!("{context}: statement timeout"))
                }
                Some("55P03") => {
                    self.metrics.record_timeout();
                    KoloError::Timeout(format!("{context}: lock timeout"))
                }
                Some("23505") => {
                    self.metrics.record_conflict();
                    KoloError::Conflict(format!("{context}: duplicate resource"))
                }
                _ => KoloError::Store(format!("{context}: {error}")),
            },
            _ => KoloError::Store(format!("{context}: {error}")),
        }
    }

    /// Refuse to change `AllowNegativeBalance` once the account has postings.
    async fn assert_negative_balance_change_allowed(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
        organisation_id: Option<LedgerId>,
        requested: bool,
    ) -> Result<(), KoloError> {
        // EXISTS stops at the first posting; COUNT had to walk every line
        // on an account that may carry millions of them just to answer
        // "has anything been posted?". Reading inside the caller's
        // transaction keeps it consistent with the UPDATE that follows.
        let current: Option<(bool, bool, String)> = sqlx::query_as(&format!(
            r#"SELECT a."AllowNegativeBalance",
                      EXISTS (
                          SELECT 1 FROM {schema}."JournalLines" l WHERE l."AccountId" = a."Id"
                      ),
                      a."Code"
               FROM {schema}."Accounts" a
               WHERE a."Id" = $1::uuid
                 AND a."OrganisationId" IS NOT DISTINCT FROM $2::uuid"#,
            schema = self.schema
        ))
        .bind(account_id.to_string())
        .bind(organisation_id.map(|id| id.to_string()))
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| self.map_store_error("update_account", error))?;
        let Some((existing, has_postings, code)) = current else {
            return Err(KoloError::NotFound(format!(
                "Account {account_id} not found."
            )));
        };
        if requested != existing && has_postings {
            return Err(KoloError::Validation(format!(
                "Account '{code}' has journal postings; AllowNegativeBalance cannot be \
                     changed after the first posting."
            )));
        }
        Ok(())
    }

    /// Load the mutable policy fields needed to admit or refuse an update.
    ///
    /// Returns `(type, allow_contra, minimum_balance, maximum_balance,
    /// minimum_transaction_amount, maximum_transaction_amount, code)`.
    #[allow(clippy::type_complexity)]
    async fn load_account_policy(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
        organisation_id: Option<LedgerId>,
    ) -> Result<
        (
            AccountType,
            bool,
            Option<Money>,
            Option<Money>,
            Option<Money>,
            Option<Money>,
            String,
        ),
        KoloError,
    > {
        let row: Option<(
            String,
            bool,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
        )> = sqlx::query_as(&format!(
            r#"SELECT a."Type", a."AllowContraNormalPosting", a."MinimumBalance"::text,
                          a."MaximumBalance"::text, a."MinimumTransactionAmount"::text,
                          a."MaximumTransactionAmount"::text, a."Code"
                   FROM {schema}."Accounts" a
                   WHERE a."Id" = $1::uuid
                     AND a."OrganisationId" IS NOT DISTINCT FROM $2::uuid"#,
            schema = self.schema
        ))
        .bind(account_id.to_string())
        .bind(organisation_id.map(|id| id.to_string()))
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| self.map_store_error("update_account", error))?;
        let Some((
            account_type,
            allow_contra,
            minimum_balance,
            maximum_balance,
            minimum_transaction_amount,
            maximum_transaction_amount,
            code,
        )) = row
        else {
            return Err(KoloError::NotFound(format!(
                "Account {account_id} not found."
            )));
        };
        let account_type = account_type_from_text(&account_type)
            .ok_or_else(|| KoloError::Store("unknown account type".to_owned()))?;
        Ok((
            account_type,
            allow_contra,
            parse_optional_money(minimum_balance)?,
            parse_optional_money(maximum_balance)?,
            parse_optional_money(minimum_transaction_amount)?,
            parse_optional_money(maximum_transaction_amount)?,
            code,
        ))
    }

    /// C# `EnsureContraNormalPostingIsMutableAsync`: disabling the opt-in is
    /// refused while any contra-side line exists, because a later full reversal
    /// of that line would throw and leave the correction impossible.
    async fn assert_contra_normal_change_allowed(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
        account_type: AccountType,
        current: bool,
        code: &str,
        requested: bool,
    ) -> Result<(), KoloError> {
        if requested == current || requested {
            return Ok(());
        }
        let contra_entry = match account_type {
            AccountType::Asset | AccountType::Expense => "Credit",
            AccountType::Liability | AccountType::Equity | AccountType::Revenue => "Debit",
        };
        let exists: bool = sqlx::query_scalar(&format!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM {schema}."JournalLines" l
                   WHERE l."AccountId" = $1::uuid AND l."EntryType" = $2
               )"#,
            schema = self.schema
        ))
        .bind(account_id.to_string())
        .bind(contra_entry)
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| self.map_store_error("update_account", error))?;
        if exists {
            return Err(KoloError::Validation(format!(
                "Account '{code}' has contra-normal journal postings; \
                 AllowContraNormalPosting cannot be disabled."
            )));
        }
        Ok(())
    }

    /// Current natural balance across the tenant's postings (C# `GetBalanceAsync`).
    async fn current_natural_balance(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
        organisation_id: Option<LedgerId>,
        account_type: AccountType,
    ) -> Result<Money, KoloError> {
        let (debits, credits): (String, String) = sqlx::query_as(&format!(
            r#"SELECT
                   COALESCE(SUM(CASE WHEN l."EntryType" = 'Debit' THEN l."Amount" ELSE 0 END), 0)::numeric(20,8)::text,
                   COALESCE(SUM(CASE WHEN l."EntryType" = 'Credit' THEN l."Amount" ELSE 0 END), 0)::numeric(20,8)::text
               FROM {schema}."JournalLines" l
               JOIN {schema}."JournalEntries" e ON e."Id" = l."JournalEntryId"
               WHERE l."AccountId" = $1::uuid
                 AND e."OrganisationId" IS NOT DISTINCT FROM $2::uuid"#,
            schema = self.schema
        ))
        .bind(account_id.to_string())
        .bind(organisation_id.map(|id| id.to_string()))
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| self.map_store_error("update_account", error))?;
        let debits = Money::parse(&debits)?;
        let credits = Money::parse(&credits)?;
        match account_type {
            AccountType::Asset | AccountType::Expense => debits.checked_sub(credits),
            AccountType::Liability | AccountType::Equity | AccountType::Revenue => {
                credits.checked_sub(debits)
            }
        }
    }

    /// C# floor rules: enabling the opt-in activates the stored floor, and a
    /// new floor may not sit above the account's current balance.
    #[allow(clippy::too_many_arguments)]
    async fn assert_floor_change_allowed(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
        organisation_id: Option<LedgerId>,
        account_type: AccountType,
        current_opt_in: bool,
        stored_floor: Option<Money>,
        requested_opt_in: Option<bool>,
        requested_floor: Option<Money>,
        clear_floor: bool,
    ) -> Result<(), KoloError> {
        let enabling = requested_opt_in == Some(true) && !current_opt_in;
        let new_floor = if clear_floor {
            None
        } else {
            requested_floor.or(stored_floor)
        };
        let activates_floor = new_floor.is_some() && requested_opt_in.unwrap_or(current_opt_in);
        if !enabling && !(requested_floor.is_some() && activates_floor) {
            return Ok(());
        }
        let balance = self
            .current_natural_balance(tx, account_id, organisation_id, account_type)
            .await?;
        if let Some(floor) = new_floor {
            // Compare normalised values: `Money` derives `Ord` on raw units, so
            // `-100.00000000 < -500` is wrong when the scales differ.
            if balance.checked_sub(floor)?.units() < 0 {
                return Err(KoloError::Validation(format!(
                    "Account {account_id} current balance {} is below the minimum balance {}; \
                     lower or clear the floor first.",
                    balance.format_f8(),
                    floor.format_f8()
                )));
            }
        }
        Ok(())
    }

    /// Cross-field bounds must stay ordered after applying an update, and a new
    /// ceiling may not sit below the account's current natural balance.
    #[allow(clippy::too_many_arguments)]
    async fn assert_policy_bounds_change_allowed(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
        organisation_id: Option<LedgerId>,
        account_type: AccountType,
        stored_minimum_balance: Option<Money>,
        stored_maximum_balance: Option<Money>,
        stored_minimum_transaction_amount: Option<Money>,
        stored_maximum_transaction_amount: Option<Money>,
        update: &AccountPolicyUpdate,
    ) -> Result<(), KoloError> {
        let minimum_balance = effective(
            update.clear_minimum_balance,
            update.minimum_balance,
            stored_minimum_balance,
        );
        let maximum_balance = effective(
            update.clear_maximum_balance,
            update.maximum_balance,
            stored_maximum_balance,
        );
        let minimum_transaction_amount = effective(
            update.clear_minimum_transaction_amount,
            update.minimum_transaction_amount,
            stored_minimum_transaction_amount,
        );
        let maximum_transaction_amount = effective(
            update.clear_maximum_transaction_amount,
            update.maximum_transaction_amount,
            stored_maximum_transaction_amount,
        );
        reject_crossed(
            minimum_balance,
            maximum_balance,
            "minimumBalance must not exceed maximumBalance",
        )?;
        reject_crossed(
            minimum_transaction_amount,
            maximum_transaction_amount,
            "minimumTransactionAmount must not exceed maximumTransactionAmount",
        )?;
        if let Some(ceiling) = update.maximum_balance {
            let balance = self
                .current_natural_balance(tx, account_id, organisation_id, account_type)
                .await?;
            if ceiling.checked_sub(balance)?.units() < 0 {
                return Err(KoloError::Validation(format!(
                    "Account {account_id} current balance {} is above the maximum balance {}; \
                     raise or clear the ceiling first.",
                    balance.format_f8(),
                    ceiling.format_f8()
                )));
            }
        }
        Ok(())
    }

    /// Hard ceiling on chart depth, mirroring the `0008` backfill guard.
    const MAX_ACCOUNT_DEPTH: usize = 32;

    /// Load `(parent, code, path)` for one account inside the caller's tx.
    async fn load_path_link(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
    ) -> Result<(Option<LedgerId>, String, Option<String>), KoloError> {
        let row: Option<(Option<String>, String, Option<String>)> = sqlx::query_as(&format!(
            r#"SELECT "ParentAccountId"::text, "Code", "Path"
               FROM {schema}."Accounts"
               WHERE "Id" = $1::uuid"#,
            schema = self.schema
        ))
        .bind(account_id.to_string())
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| self.map_store_error("account_path", error))?;
        let Some((parent, code, path)) = row else {
            return Err(KoloError::Validation(format!(
                "Parent account {account_id} not found."
            )));
        };
        let parent = parent
            .as_deref()
            .map(LedgerId::parse_dotnet_str)
            .transpose()
            .map_err(|_| KoloError::Store("invalid parent account id".to_owned()))?;
        Ok((parent, code, path))
    }

    /// Backfill `"Path"` up the ancestor chain when a legacy row has `NULL`.
    ///
    /// Walks up to the nearest known path (or the root), then rewrites the
    /// chain top-down so each derived path is built from its parent.
    async fn ensure_ancestor_paths(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        node_id: LedgerId,
    ) -> Result<(), KoloError> {
        let mut chain = Vec::new();
        let mut current = Some(node_id);
        while let Some(id) = current {
            let (parent, code, path) = self.load_path_link(tx, id).await?;
            let known = path.is_some();
            chain.push((id, code, path, parent));
            if known || parent.is_none() {
                break;
            }
            if chain.len() >= Self::MAX_ACCOUNT_DEPTH {
                return Err(KoloError::Validation(format!(
                    "Account hierarchy for {node_id} exceeds {} levels.",
                    Self::MAX_ACCOUNT_DEPTH
                )));
            }
            current = parent;
        }

        let mut parent_path: Option<String> = None;
        for (id, code, stored, _parent) in chain.into_iter().rev() {
            if let Some(stored) = stored {
                parent_path = Some(stored);
                continue;
            }
            let prefix = parent_path.as_deref().unwrap_or("/");
            let derived = format!("{prefix}{code}/");
            sqlx::query(&format!(
                r#"UPDATE {schema}."Accounts" SET "Path" = $2 WHERE "Id" = $1::uuid"#,
                schema = self.schema
            ))
            .bind(id.to_string())
            .bind(derived.as_str())
            .execute(&mut **tx)
            .await
            .map_err(|error| self.map_store_error("account_path", error))?;
            parent_path = Some(derived);
        }
        Ok(())
    }

    /// Recompute `"Path"` for `account_id` and every descendant in one
    /// statement. The account's parent path must already be correct.
    async fn recompute_subtree_paths(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
    ) -> Result<(), KoloError> {
        sqlx::query(&format!(
            r#"WITH RECURSIVE subtree ("Id", path, depth) AS (
                   SELECT a."Id",
                          (COALESCE(p."Path", '/') || a."Code" || '/')::text,
                          1
                   FROM {schema}."Accounts" a
                   LEFT JOIN {schema}."Accounts" p ON p."Id" = a."ParentAccountId"
                   WHERE a."Id" = $1::uuid
                 UNION ALL
                   SELECT child."Id",
                          (anc.path || child."Code" || '/')::text,
                          anc.depth + 1
                   FROM {schema}."Accounts" child
                   JOIN subtree anc ON child."ParentAccountId" = anc."Id"
                   WHERE anc.depth < {max}
               )
               UPDATE {schema}."Accounts" a
               SET "Path" = subtree.path
               FROM subtree
               WHERE a."Id" = subtree."Id"
                 AND a."Path" IS DISTINCT FROM subtree.path"#,
            schema = self.schema,
            max = Self::MAX_ACCOUNT_DEPTH,
        ))
        .bind(account_id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(|error| self.map_store_error("account_path", error))?;
        Ok(())
    }

    /// Refuse a reparent that would make `account_id` its own ancestor.
    async fn assert_parent_not_in_subtree(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account_id: LedgerId,
        new_parent: LedgerId,
    ) -> Result<(), KoloError> {
        if new_parent == account_id {
            return Err(KoloError::Validation(format!(
                "Account {account_id} cannot be its own parent."
            )));
        }
        let is_descendant: bool = sqlx::query_scalar(&format!(
            r#"WITH RECURSIVE descendants ("Id", depth) AS (
                   SELECT "Id", 1
                   FROM {schema}."Accounts"
                   WHERE "Id" = $1::uuid
                 UNION ALL
                   SELECT child."Id", anc.depth + 1
                   FROM {schema}."Accounts" child
                   JOIN descendants anc ON child."ParentAccountId" = anc."Id"
                   WHERE anc.depth < {max}
               )
               SELECT EXISTS (SELECT 1 FROM descendants WHERE "Id" = $2::uuid)"#,
            schema = self.schema,
            max = Self::MAX_ACCOUNT_DEPTH,
        ))
        .bind(account_id.to_string())
        .bind(new_parent.to_string())
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| self.map_store_error("account_path", error))?;
        if is_descendant {
            return Err(KoloError::Validation(format!(
                "Account {account_id} cannot be reparented under its descendant {new_parent}."
            )));
        }
        Ok(())
    }

    /// Derive the path for `code` under `parent_id`, backfilling legacy
    /// ancestors first.
    async fn derived_path(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        parent_id: Option<LedgerId>,
        code: &str,
    ) -> Result<String, KoloError> {
        let Some(parent_id) = parent_id else {
            return Ok(format!("/{code}/"));
        };
        self.ensure_ancestor_paths(tx, parent_id).await?;
        let (_, _, path) = self.load_path_link(tx, parent_id).await?;
        let Some(parent_path) = path else {
            return Err(KoloError::Validation(format!(
                "Parent account {parent_id} has no derivable path."
            )));
        };
        Ok(format!("{parent_path}{code}/"))
    }
}

#[async_trait]
impl KoloStore for PostgresStore {
    async fn update_account(
        &self,
        account_id: LedgerId,
        organisation_id: Option<LedgerId>,
        update: AccountPolicyUpdate,
        updated_by_user_id: Option<String>,
    ) -> Result<(), KoloError> {
        let sql = format!(
            r#"UPDATE {schema}."Accounts"
               SET "Name" = COALESCE($3, "Name"),
                   "MetadataJson" = COALESCE($4::jsonb, "MetadataJson"),
                   "AllowNegativeBalance" = COALESCE($5::bool, "AllowNegativeBalance"),
                   "AllowContraNormalPosting" = COALESCE($6::bool, "AllowContraNormalPosting"),
                   "MinimumBalance" = CASE WHEN $9::bool THEN NULL ELSE COALESCE($8::numeric, "MinimumBalance") END,
                   "MaximumBalance" = CASE WHEN $10::bool THEN NULL ELSE COALESCE($11::numeric, "MaximumBalance") END,
                   "MinimumTransactionAmount" = CASE WHEN $12::bool THEN NULL ELSE COALESCE($13::numeric, "MinimumTransactionAmount") END,
                   "MaximumTransactionAmount" = CASE WHEN $14::bool THEN NULL ELSE COALESCE($15::numeric, "MaximumTransactionAmount") END,
                   "AllowedPostingSides" = COALESCE($16, "AllowedPostingSides"),
                   "Code" = COALESCE($17, "Code"),
                   "ParentAccountId" = CASE WHEN $18::bool THEN $19::uuid ELSE "ParentAccountId" END,
                   "UpdatedAt" = clock_timestamp(),
                   "UpdatedByUserId" = $7
               WHERE "Id" = $1::uuid
                 AND "OrganisationId" IS NOT DISTINCT FROM $2::uuid"#,
            schema = self.schema
        );
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| self.map_store_error("update_account: begin", error))?;
        // Serialize policy changes with postings on this tenant chain, and
        // with postings to a shared system account.
        self.lock_chain(&mut tx, organisation_id).await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("account:{account_id}"))
            .execute(&mut *tx)
            .await
            .map_err(|error| self.map_store_error("update_account: lock", error))?;
        self.set_tenant_local(&mut tx, organisation_id).await?;
        let changes_hierarchy = update.code.is_some() || update.parent_account_id.is_some();
        if let Some(Some(new_parent)) = update.parent_account_id {
            self.assert_parent_not_in_subtree(&mut tx, account_id, new_parent)
                .await?;
        }
        if let Some(requested) = update.allow_negative_balance {
            self.assert_negative_balance_change_allowed(
                &mut tx,
                account_id,
                organisation_id,
                requested,
            )
            .await?;
        }
        if update.touches_policy() {
            let (
                account_type,
                current_opt_in,
                stored_floor,
                stored_ceiling,
                stored_line_floor,
                stored_line_ceiling,
                code,
            ) = self
                .load_account_policy(&mut tx, account_id, organisation_id)
                .await?;
            if let Some(requested) = update.allow_contra_normal_posting {
                self.assert_contra_normal_change_allowed(
                    &mut tx,
                    account_id,
                    account_type,
                    current_opt_in,
                    &code,
                    requested,
                )
                .await?;
            }
            self.assert_floor_change_allowed(
                &mut tx,
                account_id,
                organisation_id,
                account_type,
                current_opt_in,
                stored_floor,
                update.allow_contra_normal_posting,
                update.minimum_balance,
                update.clear_minimum_balance,
            )
            .await?;
            self.assert_policy_bounds_change_allowed(
                &mut tx,
                account_id,
                organisation_id,
                account_type,
                stored_floor,
                stored_ceiling,
                stored_line_floor,
                stored_line_ceiling,
                &update,
            )
            .await?;
        }
        let result = sqlx::query(sql.as_str())
            .bind(account_id.to_string())
            .bind(organisation_id.map(|id| id.to_string()))
            .bind(update.name)
            .bind(update.metadata_json)
            .bind(update.allow_negative_balance)
            .bind(update.allow_contra_normal_posting)
            .bind(updated_by_user_id)
            .bind(update.minimum_balance.map(|value| value.format_f8()))
            .bind(update.clear_minimum_balance)
            .bind(update.clear_maximum_balance)
            .bind(update.maximum_balance.map(|value| value.format_f8()))
            .bind(update.clear_minimum_transaction_amount)
            .bind(
                update
                    .minimum_transaction_amount
                    .map(|value| value.format_f8()),
            )
            .bind(update.clear_maximum_transaction_amount)
            .bind(
                update
                    .maximum_transaction_amount
                    .map(|value| value.format_f8()),
            )
            .bind(update.allowed_posting_sides.map(|value| value.as_db_str()))
            .bind(update.code.as_deref())
            .bind(update.parent_account_id.is_some())
            .bind(update.parent_account_id.flatten().map(|id| id.to_string()))
            .execute(&mut *tx)
            .await
            .map_err(|error| self.map_store_error("update_account", error))?;
        if result.rows_affected() == 0 {
            return Err(KoloError::NotFound(format!(
                "Account {account_id} not found."
            )));
        }
        if changes_hierarchy {
            let (parent, _, _) = self.load_path_link(&mut tx, account_id).await?;
            if let Some(parent) = parent {
                self.ensure_ancestor_paths(&mut tx, parent).await?;
            }
            self.recompute_subtree_paths(&mut tx, account_id).await?;
        }
        tx.commit()
            .await
            .map_err(|error| self.map_store_error("update_account: commit", error))?;
        Ok(())
    }

    async fn create_account(&self, new: NewAccount) -> Result<Account, KoloError> {
        // The schema is validated in `connect`; every caller-supplied value
        // below is bound, never interpolated. Column names are the C# EF Core
        // baseline ("Accounts"), so the Rust writer targets the same table as
        // the .NET package.
        let insert = format!(
            "INSERT INTO {schema}.\"Accounts\" \
             (\"Id\", \"Code\", \"Name\", \"Type\", \"Currency\", \"OrganisationId\", \
              \"IsSystem\", \"AllowNegativeBalance\", \"AllowContraNormalPosting\", \
              \"MinimumBalance\", \"ParentAccountId\", \"MetadataJson\", \
              \"MaximumBalance\", \"MinimumTransactionAmount\", \"MaximumTransactionAmount\", \
              \"AllowedPostingSides\", \"Path\", \
              \"CreatedAt\", \"UpdatedAt\", \"CreatedByUserId\") \
             VALUES \
             ($1::uuid, $2, $3, $4, $5, $6::uuid, false, $8::bool, $9::bool, \
              $10::numeric, $11::uuid, $12::jsonb, \
              $13::numeric, $14::numeric, $15::numeric, $16, $17, \
              clock_timestamp(), clock_timestamp(), $7) \
             RETURNING \"Id\"::text, \"OrganisationId\"::text, \
              (extract(epoch FROM \"CreatedAt\") * 1000000000)::bigint, \"Path\"",
            schema = self.schema,
        );

        let account_id = new.id.to_string();
        let organisation_id = new.organisation_id.map(|id| id.to_string());
        let account_type = account_type_to_text(new.account_type);

        let mut tx = Some(self.begin_tenant_tx(new.organisation_id).await?);
        let path = self
            .derived_path(
                tx.as_mut().expect("tenant transaction"),
                new.parent_account_id,
                &new.code,
            )
            .await?;
        let (id_text, organisation_id_text, created_at_nanos, path_text): (
            String,
            Option<String>,
            i64,
            Option<String>,
        ) = crate::rls_exec!(
            self,
            tx,
            sqlx::query_as(insert.as_str())
                .bind(account_id.as_str())
                .bind(new.code.as_str())
                .bind(new.name.as_str())
                .bind(account_type)
                .bind(new.currency.as_str())
                .bind(organisation_id.as_deref())
                .bind(new.created_by_user_id.as_deref())
                .bind(new.allow_negative_balance)
                .bind(new.allow_contra_normal_posting)
                .bind(new.minimum_balance.map(|value| value.format_f8()))
                .bind(new.parent_account_id.map(|id| id.to_string()))
                .bind(new.metadata_json.as_deref())
                .bind(new.maximum_balance.map(|value| value.format_f8()))
                .bind(
                    new.minimum_transaction_amount
                        .map(|value| value.format_f8()),
                )
                .bind(
                    new.maximum_transaction_amount
                        .map(|value| value.format_f8()),
                )
                .bind(new.allowed_posting_sides.as_db_str())
                .bind(path.as_str()),
            fetch_one
        )
        .map_err(|error| self.map_store_error("create_account", error))?;
        self.commit_if_rls(tx).await?;

        let id = parse_ledger_id(&id_text)?;
        let organisation_id = match organisation_id_text {
            Some(value) => Some(parse_ledger_id(&value)?),
            None => None,
        };

        Ok(Account {
            id,
            organisation_id,
            code: new.code,
            name: new.name,
            account_type: new.account_type,
            currency: new.currency,
            is_system: false,
            parent_account_id: new.parent_account_id,
            path: path_text.or(Some(path)),
            metadata_json: new.metadata_json,
            allow_negative_balance: new.allow_negative_balance,
            allow_contra_normal_posting: new.allow_contra_normal_posting,
            minimum_balance: new.minimum_balance,
            maximum_balance: new.maximum_balance,
            minimum_transaction_amount: new.minimum_transaction_amount,
            maximum_transaction_amount: new.maximum_transaction_amount,
            allowed_posting_sides: new.allowed_posting_sides,
            created_at: Timestamp::from_unix_nanos(i128::from(created_at_nanos)),
        })
    }
}

/// Validate a schema identifier before it is interpolated into SQL.
///
/// Mirrors `[a-z_][a-z0-9_]*` and the 63-byte PostgreSQL identifier limit.
/// Rejecting quotes, semicolons, whitespace and upper case removes the
/// injection surface entirely.
pub(crate) fn validate_schema(schema: &str) -> Result<(), KoloError> {
    let valid = {
        let mut bytes = schema.bytes();
        match bytes.next() {
            Some(first) if first == b'_' || first.is_ascii_lowercase() => {
                bytes.all(|byte| byte == b'_' || byte.is_ascii_lowercase() || byte.is_ascii_digit())
            }
            _ => false,
        }
    };

    if !valid {
        return Err(KoloError::Config(format!(
            "schema must match [a-z_][a-z0-9_]*: {schema:?}"
        )));
    }
    if schema.len() > MAX_IDENTIFIER_LEN {
        return Err(KoloError::Config(format!(
            "schema must be at most {MAX_IDENTIFIER_LEN} bytes: {schema:?}"
        )));
    }
    Ok(())
}

/// Parse a canonical GUID string returned by PostgreSQL back into a
/// [`LedgerId`]. The core `FromStr` owns the .NET field layout; never rebuild
/// an id from raw bytes here.
pub(crate) fn parse_ledger_id(value: &str) -> Result<LedgerId, KoloError> {
    value.parse::<LedgerId>().map_err(|error| {
        KoloError::Store(format!("postgres returned an invalid ledger id: {error}"))
    })
}

/// Decode an optional `numeric(20,8)::text` policy value.
fn parse_optional_money(value: Option<String>) -> Result<Option<Money>, KoloError> {
    match value {
        Some(value) => Ok(Some(Money::parse(&value)?)),
        None => Ok(None),
    }
}

/// Resolve a stored policy value against a clear flag and an optional update.
fn effective(clear: bool, requested: Option<Money>, stored: Option<Money>) -> Option<Money> {
    if clear {
        None
    } else {
        requested.or(stored)
    }
}

/// Scale-safe `minimum <= maximum` invariant for a resolved policy pair.
fn reject_crossed(
    minimum: Option<Money>,
    maximum: Option<Money>,
    message: &str,
) -> Result<(), KoloError> {
    if let (Some(minimum), Some(maximum)) = (minimum, maximum) {
        if minimum.checked_sub(maximum)?.units() > 0 {
            return Err(KoloError::Validation(message.to_owned()));
        }
    }
    Ok(())
}

/// Text codec for the `"Accounts"."Type"` column. The C# model stores the
/// enum name (`HasConversion<string>()`), so the Rust writer must emit the same
/// PascalCase values to keep one schema and one meaning.
pub(crate) fn account_type_to_text(account_type: AccountType) -> &'static str {
    match account_type {
        AccountType::Asset => "Asset",
        AccountType::Liability => "Liability",
        AccountType::Equity => "Equity",
        AccountType::Revenue => "Revenue",
        AccountType::Expense => "Expense",
    }
}

/// Inverse of [`account_type_to_text`]. Every read path decodes the stored
/// PascalCase name back into the domain enum.
pub(crate) fn account_type_from_text(text: &str) -> Option<AccountType> {
    match text {
        "Asset" => Some(AccountType::Asset),
        "Liability" => Some(AccountType::Liability),
        "Equity" => Some(AccountType::Equity),
        "Revenue" => Some(AccountType::Revenue),
        "Expense" => Some(AccountType::Expense),
        _ => None,
    }
}

async fn verify_rls_mode(
    database_url: &str,
    schema: &str,
    rls_enabled: bool,
) -> Result<(), KoloError> {
    let mut conn = PgConnection::connect(database_url)
        .await
        .map_err(|error| KoloError::Store(format!("verify_rls_mode connect: {error}")))?;
    let tables: Vec<&str> = RLS_FINANCE_TABLES.to_vec();
    let rows: Vec<(String, bool)> = sqlx::query_as(
        "SELECT c.relname::text, c.relrowsecurity
         FROM pg_class c
         JOIN pg_namespace n ON n.oid = c.relnamespace
         WHERE n.nspname = $1 AND c.relname = ANY($2)",
    )
    .bind(schema)
    .bind(&tables)
    .fetch_all(&mut conn)
    .await
    .map_err(|error| KoloError::Store(format!("verify_rls_mode: {error}")))?;
    let _ = conn.close().await;

    if rows.is_empty() {
        if rls_enabled {
            return Err(KoloError::Config(format!(
                "KOLO_RLS_ENABLED=true but schema {schema:?} has no finance tables"
            )));
        }
        return Ok(());
    }

    for (name, actual) in rows {
        if actual != rls_enabled {
            return Err(KoloError::Config(format!(
                "RLS mode mismatch: KOLO_RLS_ENABLED={rls_enabled} but {schema}.{name} has relrowsecurity={actual}"
            )));
        }
    }
    Ok(())
}
