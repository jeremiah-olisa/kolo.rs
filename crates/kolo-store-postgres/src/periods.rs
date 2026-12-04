//! Accounting-period controls. Ensure is idempotent; close is the only lock.

use async_trait::async_trait;
use kolo_core::ports::PeriodStore;
use kolo_core::reads::BookRow;
use kolo_core::{KoloError, LedgerId};
use sqlx::postgres::PgRow;
use sqlx::Row;
use uuid::Uuid;

use crate::store::parse_ledger_id;
use crate::PostgresStore;

#[async_trait]
impl PeriodStore for PostgresStore {
    async fn ensure_period(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        actor: &str,
    ) -> Result<(), KoloError> {
        validate_month(year, month)?;
        let sql = format!(
            r#"INSERT INTO {schema}."AccountingPeriods"
               ("Id","Year","Month","PeriodStart","PeriodEnd","IsLocked",
                "CreatedByUserId","CreatedAt","UpdatedAt","OrganisationId")
               VALUES ($1::uuid,$2::int,$3::int,
                       make_timestamptz($2::int,$3::int,1,0,0,0,'UTC'),
                       make_timestamptz($2::int,$3::int,1,0,0,0,'UTC') + interval '1 month',
                       false,$4,now(),now(),$5::uuid)
               ON CONFLICT DO NOTHING"#,
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(Uuid::now_v7().to_string())
                .bind(year)
                .bind(month)
                .bind(actor)
                .bind(organisation_id.map(|id| id.to_string())),
            execute
        )
        .map_err(|error| KoloError::Store(format!("ensure_period: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(())
    }

    async fn ensure_future_periods(
        &self,
        organisation_id: Option<LedgerId>,
        months_ahead: u32,
        actor: &str,
    ) -> Result<Vec<(i32, i32)>, KoloError> {
        let (year, month): (i32, i32) =
            sqlx::query_as("SELECT EXTRACT(YEAR FROM now())::int, EXTRACT(MONTH FROM now())::int")
                .fetch_one(&self.pool)
                .await
                .map_err(|error| KoloError::Store(format!("current period: {error}")))?;

        let mut out = Vec::new();
        let mut y = year;
        let mut m = month;
        for _ in 0..=months_ahead {
            self.ensure_period(organisation_id, y, m, actor).await?;
            out.push((y, m));
            m += 1;
            if m > 12 {
                m = 1;
                y += 1;
            }
        }
        Ok(out)
    }

    async fn close_period(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        actor: &str,
    ) -> Result<bool, KoloError> {
        validate_month(year, month)?;
        let mut tx = self.begin_tenant_tx(organisation_id).await?;
        let org_key = organisation_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "system".to_owned());
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("{org_key}:{year}:{month}"))
            .execute(&mut *tx)
            .await
            .map_err(|error| self.map_store_error("close_period: advisory lock", error))?;

        let ensure_sql = format!(
            r#"INSERT INTO {schema}."AccountingPeriods"
               ("Id","Year","Month","PeriodStart","PeriodEnd","IsLocked",
                "CreatedByUserId","CreatedAt","UpdatedAt","OrganisationId")
               VALUES ($1::uuid,$2::int,$3::int,
                       make_timestamptz($2::int,$3::int,1,0,0,0,'UTC'),
                       make_timestamptz($2::int,$3::int,1,0,0,0,'UTC') + interval '1 month',
                       false,$4,now(),now(),$5::uuid)
               ON CONFLICT DO NOTHING"#,
            schema = self.schema
        );
        sqlx::query(ensure_sql.as_str())
            .bind(Uuid::now_v7().to_string())
            .bind(year)
            .bind(month)
            .bind(actor)
            .bind(organisation_id.map(|id| id.to_string()))
            .execute(&mut *tx)
            .await
            .map_err(|error| self.map_store_error("close_period: ensure", error))?;

        let lock_sql = format!(
            r#"UPDATE {schema}."AccountingPeriods"
               SET "IsLocked" = true, "LockedAt" = now(), "LockedByUserId" = $4,
                   "UpdatedAt" = now()
               WHERE "Year" = $2::int AND "Month" = $3::int
                 AND "OrganisationId" IS NOT DISTINCT FROM $1::uuid
                 AND NOT "IsLocked""#,
            schema = self.schema
        );
        let result = sqlx::query(lock_sql.as_str())
            .bind(organisation_id.map(|id| id.to_string()))
            .bind(year)
            .bind(month)
            .bind(actor)
            .execute(&mut *tx)
            .await
            .map_err(|error| self.map_store_error("close_period: lock", error))?;
        tx.commit()
            .await
            .map_err(|error| self.map_store_error("close_period: commit", error))?;
        Ok(result.rows_affected() > 0)
    }

    async fn set_period_locked(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        locked: bool,
        actor: &str,
    ) -> Result<bool, KoloError> {
        if locked {
            self.close_period(organisation_id, year, month, actor).await
        } else {
            validate_month(year, month)?;
            let sql = format!(
                r#"UPDATE {schema}."AccountingPeriods"
                   SET "IsLocked" = false, "LockedAt" = NULL, "LockedByUserId" = NULL,
                       "UpdatedAt" = now()
                   WHERE "Year" = $2::int AND "Month" = $3::int
                     AND "OrganisationId" IS NOT DISTINCT FROM $1::uuid"#,
                schema = self.schema
            );
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|error| KoloError::Store(format!("unlock_period: begin: {error}")))?;
            let org_key = organisation_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "system".to_owned());
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
                .bind(format!("{org_key}:{year}:{month}"))
                .execute(&mut *tx)
                .await
                .map_err(|error| KoloError::Store(format!("unlock_period: lock: {error}")))?;
            self.set_tenant_local(&mut tx, organisation_id).await?;
            let result = sqlx::query(sql.as_str())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(year)
                .bind(month)
                .execute(&mut *tx)
                .await
                .map_err(|error| KoloError::Store(format!("unlock_period: {error}")))?;
            tx.commit()
                .await
                .map_err(|error| KoloError::Store(format!("unlock_period: commit: {error}")))?;
            Ok(result.rows_affected() > 0)
        }
    }

    async fn is_period_locked(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
    ) -> Result<bool, KoloError> {
        validate_month(year, month)?;
        let sql = format!(
            r#"SELECT COALESCE(bool_or("IsLocked"), false)
               FROM {schema}."AccountingPeriods"
               WHERE "Year" = $2::int AND "Month" = $3::int
                 AND "OrganisationId" IS NOT DISTINCT FROM $1::uuid"#,
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let locked = crate::rls_exec!(
            self,
            tx,
            sqlx::query_scalar::<_, bool>(sql.as_str())
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(year)
                .bind(month),
            fetch_one
        )
        .map_err(|error| KoloError::Store(format!("is_period_locked: {error}")))?;
        self.commit_if_rls(tx).await?;
        Ok(locked)
    }
    async fn list_books(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<Vec<BookRow>, KoloError> {
        let sql = format!(
            r#"SELECT "Id"::text, "OrganisationId"::text, "Name", "Code",
                      "DefaultCurrencyCode", "IsActive"
               FROM {schema}."Books"
               WHERE "OrganisationId" IS NOT DISTINCT FROM $1::uuid
               ORDER BY "Code""#,
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        let rows = crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str()).bind(organisation_id.map(|id| id.to_string())),
            fetch_all
        )
        .map_err(|error| KoloError::Store(format!("list_books: {error}")))?;
        self.commit_if_rls(tx).await?;
        rows.into_iter().map(|row| book_row(&row)).collect()
    }

    async fn create_book(
        &self,
        organisation_id: Option<LedgerId>,
        code: String,
        name: String,
        currency: String,
        actor: &str,
    ) -> Result<BookRow, KoloError> {
        let id = Uuid::now_v7();
        let sql = format!(
            r#"INSERT INTO {schema}."Books"
               ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId",
                "IsActive","CreatedAt","CreatedByUserId")
               VALUES ($1::uuid,$2,$3,$4,'General',$5::uuid,true,now(),$6)"#,
            schema = self.schema
        );
        let mut tx = self.tenant_tx_if_rls(organisation_id).await?;
        crate::rls_exec!(
            self,
            tx,
            sqlx::query(sql.as_str())
                .bind(id.to_string())
                .bind(&name)
                .bind(&code)
                .bind(&currency)
                .bind(organisation_id.map(|id| id.to_string()))
                .bind(actor),
            execute
        )
        .map_err(|error| self.map_store_error("create_book", error))?;
        self.commit_if_rls(tx).await?;
        Ok(BookRow {
            id: parse_ledger_id(&id.to_string())?,
            organisation_id,
            name,
            code,
            currency,
            is_active: true,
        })
    }
}

fn book_row(row: &PgRow) -> Result<BookRow, KoloError> {
    Ok(BookRow {
        id: parse_ledger_id(row.get::<String, _>(0).as_str())?,
        organisation_id: match row.get::<Option<String>, _>(1) {
            Some(value) => Some(parse_ledger_id(value.as_str())?),
            None => None,
        },
        name: row.get(2),
        code: row.get(3),
        currency: row.get(4),
        is_active: row.get(5),
    })
}

fn validate_month(year: i32, month: i32) -> Result<(), KoloError> {
    if !(1..=12).contains(&month) {
        return Err(KoloError::Validation("month must be 1..=12".to_owned()));
    }
    if !(1970..=9999).contains(&year) {
        return Err(KoloError::Validation("year must be 1970..=9999".to_owned()));
    }
    Ok(())
}
