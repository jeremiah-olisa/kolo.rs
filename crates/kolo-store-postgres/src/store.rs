//! The [`PostgresStore`] type, its connection lifecycle, the account CRUD
//! port impl and the shared id/type codecs.

use async_trait::async_trait;
use kolo_core::ports::KoloStore;
use kolo_core::records::{Account, AccountType, NewAccount};
use kolo_core::{KoloError, LedgerId, Money, Timestamp};
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::Executor;

use crate::constants::{DEFAULT_MAX_CONNECTIONS, MAX_IDENTIFIER_LEN};

/// A PostgreSQL-backed [`KoloStore`].
#[derive(Clone, Debug)]
pub struct PostgresStore {
    pub(crate) pool: PgPool,
    pub(crate) schema: String,
}

impl PostgresStore {
    /// Connect to PostgreSQL and pin `search_path` on every pooled
    /// connection.
    ///
    /// `schema` must be a plain PostgreSQL identifier (`[a-z_][a-z0-9_]*`) so
    /// it can be interpolated safely into the `SET search_path` statement and
    /// into schema-qualified table names. Connection string and credentials
    /// stay in `database_url` and are never interpolated into SQL.
    pub async fn connect(database_url: &str, schema: &str) -> Result<Self, KoloError> {
        validate_schema(schema)?;

        let search_path = format!("SET search_path TO {schema}, public");
        let options = PgPoolOptions::new()
            .max_connections(DEFAULT_MAX_CONNECTIONS)
            .after_connect(move |connection, _metadata| {
                let search_path = search_path.clone();
                Box::pin(async move {
                    connection.execute(search_path.as_str()).await?;
                    Ok(())
                })
            });

        let pool = options
            .connect(database_url)
            .await
            .map_err(|error| KoloError::Store(format!("postgres connection failed: {error}")))?;

        Ok(Self {
            pool,
            schema: schema.to_owned(),
        })
    }

    /// The underlying pool, for callers that need to compose transactions.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Refuse to change `AllowNegativeBalance` once the account has postings.
    async fn assert_negative_balance_change_allowed(
        &self,
        account_id: LedgerId,
        organisation_id: Option<LedgerId>,
        requested: bool,
    ) -> Result<(), KoloError> {
        // EXISTS stops at the first posting; COUNT had to walk every line
        // on an account that may carry millions of them just to answer
        // "has anything been posted?".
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
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| KoloError::Store(format!("update_account: {error}")))?;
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
}

#[async_trait]
impl KoloStore for PostgresStore {
    async fn update_account(
        &self,
        account_id: LedgerId,
        organisation_id: Option<LedgerId>,
        name: Option<String>,
        metadata_json: Option<String>,
        allow_negative_balance: Option<bool>,
        allow_contra_normal_posting: Option<bool>,
        minimum_balance: Option<Money>,
        clear_minimum_balance: bool,
        updated_by_user_id: Option<String>,
    ) -> Result<(), KoloError> {
        if let Some(requested) = allow_negative_balance {
            self.assert_negative_balance_change_allowed(account_id, organisation_id, requested)
                .await?;
        }
        let sql = format!(
            r#"UPDATE {schema}."Accounts"
               SET "Name" = COALESCE($3, "Name"),
                   "MetadataJson" = COALESCE($4::jsonb, "MetadataJson"),
                   "AllowNegativeBalance" = COALESCE($5::bool, "AllowNegativeBalance"),
                   "AllowContraNormalPosting" = COALESCE($6::bool, "AllowContraNormalPosting"),
                   "MinimumBalance" = CASE WHEN $9::bool THEN NULL ELSE COALESCE($8::numeric, "MinimumBalance") END,
                   "UpdatedAt" = clock_timestamp(),
                   "UpdatedByUserId" = $7
               WHERE "Id" = $1::uuid
                 AND "OrganisationId" IS NOT DISTINCT FROM $2::uuid"#,
            schema = self.schema
        );
        let result = sqlx::query(sql.as_str())
            .bind(account_id.to_string())
            .bind(organisation_id.map(|id| id.to_string()))
            .bind(name)
            .bind(metadata_json)
            .bind(allow_negative_balance)
            .bind(allow_contra_normal_posting)
            .bind(updated_by_user_id)
            .bind(minimum_balance.map(|value| value.format_f8()))
            .bind(clear_minimum_balance)
            .execute(&self.pool)
            .await
            .map_err(|error| KoloError::Store(format!("update_account: {error}")))?;
        if result.rows_affected() == 0 {
            return Err(KoloError::NotFound(format!(
                "Account {account_id} not found."
            )));
        }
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
              \"CreatedAt\", \"UpdatedAt\", \"CreatedByUserId\") \
             VALUES \
             ($1::uuid, $2, $3, $4, $5, $6::uuid, false, $8::bool, $9::bool, \
              $10::numeric, $11::uuid, $12::jsonb, \
              clock_timestamp(), clock_timestamp(), $7) \
             RETURNING \"Id\"::text, \"OrganisationId\"::text, \
              (extract(epoch FROM \"CreatedAt\") * 1000000000)::bigint",
            schema = self.schema,
        );

        let account_id = new.id.to_string();
        let organisation_id = new.organisation_id.map(|id| id.to_string());
        let account_type = account_type_to_text(new.account_type);

        let (id_text, organisation_id_text, created_at_nanos): (String, Option<String>, i64) =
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
                .fetch_one(&self.pool)
                .await
                .map_err(|error| {
                    KoloError::Store(format!("create_account: insert failed: {error}"))
                })?;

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
            metadata_json: new.metadata_json,
            allow_negative_balance: new.allow_negative_balance,
            allow_contra_normal_posting: new.allow_contra_normal_posting,
            minimum_balance: new.minimum_balance,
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
