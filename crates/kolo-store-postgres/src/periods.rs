//! Accounting-period controls. Ensure is idempotent; close is the only lock.

use async_trait::async_trait;
use kolo_core::ports::PeriodStore;
use kolo_core::{KoloError, LedgerId};
use uuid::Uuid;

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
        sqlx::query(sql.as_str())
            .bind(Uuid::now_v7().to_string())
            .bind(year)
            .bind(month)
            .bind(actor)
            .bind(organisation_id.map(|id| id.to_string()))
            .execute(&self.pool)
            .await
            .map_err(|error| KoloError::Store(format!("ensure_period: {error}")))?;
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
        self.ensure_period(organisation_id, year, month, actor)
            .await?;
        let sql = format!(
            r#"UPDATE {schema}."AccountingPeriods"
               SET "IsLocked" = true, "LockedAt" = now(), "LockedByUserId" = $4,
                   "UpdatedAt" = now()
               WHERE "Year" = $2::int AND "Month" = $3::int
                 AND "OrganisationId" IS NOT DISTINCT FROM $1::uuid"#,
            schema = self.schema
        );
        let result = sqlx::query(sql.as_str())
            .bind(organisation_id.map(|id| id.to_string()))
            .bind(year)
            .bind(month)
            .bind(actor)
            .execute(&self.pool)
            .await
            .map_err(|error| KoloError::Store(format!("close_period: {error}")))?;
        Ok(result.rows_affected() > 0)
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
        sqlx::query_scalar::<_, bool>(sql.as_str())
            .bind(organisation_id.map(|id| id.to_string()))
            .bind(year)
            .bind(month)
            .fetch_one(&self.pool)
            .await
            .map_err(|error| KoloError::Store(format!("is_period_locked: {error}")))
    }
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
