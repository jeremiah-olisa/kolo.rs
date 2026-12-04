//! Canonical SQL projections. No ids and no timestamps other than the
//! business date columns listed by the harness.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use crate::constants::{AUDIT_TABLE, SCHEMA};
use crate::error::DiffError;

pub async fn project_all(
    pool: &PgPool,
    tenant: &str,
) -> Result<BTreeMap<&'static str, Vec<Value>>, DiffError> {
    let mut tables = BTreeMap::new();
    tables.insert("Accounts", accounts(pool, tenant).await?);
    tables.insert("Books", books(pool, tenant).await?);
    tables.insert("Periods", periods(pool, tenant).await?);
    tables.insert("JournalEntries", journal_entries(pool, tenant).await?);
    tables.insert("JournalLines", journal_lines(pool, tenant).await?);
    Ok(tables)
}

pub async fn accounts(pool: &PgPool, tenant: &str) -> Result<Vec<Value>, DiffError> {
    let sql = format!(
        "SELECT \"Code\", \"Name\", \"Type\", \"Currency\", \"IsSystem\", \
                \"AllowNegativeBalance\", \"AllowContraNormalPosting\", \
                \"MinimumBalance\"::text \
         FROM {SCHEMA}.\"Accounts\" WHERE \"OrganisationId\" = $1::uuid ORDER BY \"Code\""
    );
    let rows = sqlx::query(&sql)
        .bind(tenant)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(json!({
            "code": row.try_get::<String, _>(0).map_err(db)?,
            "name": row.try_get::<String, _>(1).map_err(db)?,
            "type": row.try_get::<String, _>(2).map_err(db)?,
            "currency": row.try_get::<String, _>(3).map_err(db)?,
            "isSystem": row.try_get::<bool, _>(4).map_err(db)?,
            "allowNegativeBalance": row.try_get::<bool, _>(5).map_err(db)?,
            "allowContraNormalPosting": row.try_get::<bool, _>(6).map_err(db)?,
            "minimumBalance": row.try_get::<Option<String>, _>(7).map_err(db)?,
        }));
    }
    Ok(out)
}

pub async fn books(pool: &PgPool, tenant: &str) -> Result<Vec<Value>, DiffError> {
    let sql = format!(
        "SELECT \"Name\", \"Code\", \"Type\", \"OrganisationId\"::text \
         FROM {SCHEMA}.\"Books\" WHERE \"OrganisationId\" = $1::uuid ORDER BY \"Code\""
    );
    let rows = sqlx::query(&sql)
        .bind(tenant)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(json!({
            "name": row.try_get::<String, _>(0).map_err(db)?,
            "code": row.try_get::<String, _>(1).map_err(db)?,
            "type": row.try_get::<String, _>(2).map_err(db)?,
            "organisation": row.try_get::<String, _>(3).map_err(db)?,
        }));
    }
    Ok(out)
}

pub async fn periods(pool: &PgPool, tenant: &str) -> Result<Vec<Value>, DiffError> {
    let sql = format!(
        "SELECT \"Year\", \"Month\", \
                to_char(\"PeriodStart\" AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                to_char((\"PeriodEnd\" - interval '1 microsecond') AT TIME ZONE 'UTC', \
                        'YYYY-MM-DD'), \
                \"IsLocked\" \
         FROM {SCHEMA}.\"AccountingPeriods\" WHERE \"OrganisationId\" = $1::uuid \
         ORDER BY \"Year\", \"Month\""
    );
    let rows = sqlx::query(&sql)
        .bind(tenant)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(json!({
            "year": row.try_get::<i32, _>(0).map_err(db)?,
            "month": row.try_get::<i32, _>(1).map_err(db)?,
            "start": row.try_get::<String, _>(2).map_err(db)?,
            "end": row.try_get::<String, _>(3).map_err(db)?,
            "isLocked": row.try_get::<bool, _>(4).map_err(db)?,
        }));
    }
    Ok(out)
}

pub async fn journal_entries(pool: &PgPool, tenant: &str) -> Result<Vec<Value>, DiffError> {
    let sql = format!(
        "SELECT e.\"SequenceNumber\", e.\"Reference\", e.\"Description\", e.\"Source\", \
                CASE WHEN e.\"IsReversal\" THEN 'REVERSAL_TIMESTAMP' \
                     ELSE to_char(e.\"EntryDate\" AT TIME ZONE 'UTC', \
                                  'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END, \
                e.\"IsReversal\", e.\"ReversalReason\", b.\"Code\", e.\"OrganisationId\"::text \
         FROM {SCHEMA}.\"JournalEntries\" e \
         JOIN {SCHEMA}.\"Books\" b ON b.\"Id\" = e.\"BookId\" \
         WHERE e.\"OrganisationId\" = $1::uuid ORDER BY e.\"SequenceNumber\""
    );
    let rows = sqlx::query(&sql)
        .bind(tenant)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(json!({
            "sequence": row.try_get::<i64, _>(0).map_err(db)?,
            "reference": row.try_get::<String, _>(1).map_err(db)?,
            "description": row.try_get::<String, _>(2).map_err(db)?,
            "source": row.try_get::<String, _>(3).map_err(db)?,
            "entryDate": row.try_get::<String, _>(4).map_err(db)?,
            "isReversal": row.try_get::<bool, _>(5).map_err(db)?,
            "reversalReason": row.try_get::<Option<String>, _>(6).map_err(db)?,
            "bookCode": row.try_get::<String, _>(7).map_err(db)?,
            "organisation": row.try_get::<String, _>(8).map_err(db)?,
        }));
    }
    Ok(out)
}

pub async fn journal_lines(pool: &PgPool, tenant: &str) -> Result<Vec<Value>, DiffError> {
    let sql = format!(
        "SELECT e.\"SequenceNumber\", a.\"Code\", l.\"Amount\"::text, l.\"EntryType\", \
                l.\"Currency\", l.\"BalanceBefore\"::text, l.\"BalanceAfter\"::text \
         FROM {SCHEMA}.\"JournalLines\" l \
         JOIN {SCHEMA}.\"JournalEntries\" e ON e.\"Id\" = l.\"JournalEntryId\" \
         JOIN {SCHEMA}.\"Accounts\" a ON a.\"Id\" = l.\"AccountId\" \
         WHERE e.\"OrganisationId\" = $1::uuid \
         ORDER BY e.\"SequenceNumber\", a.\"Code\", l.\"EntryType\", l.\"Amount\", \
                  l.\"BalanceBefore\", l.\"BalanceAfter\""
    );
    let rows = sqlx::query(&sql)
        .bind(tenant)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let entry_type: String = row.try_get::<String, _>(3).map_err(db)?;
        out.push(json!({
            "entrySequence": row.try_get::<i64, _>(0).map_err(db)?,
            "accountCode": row.try_get::<String, _>(1).map_err(db)?,
            "amount": row.try_get::<String, _>(2).map_err(db)?,
            "isDebit": entry_type == "Debit",
            "currency": row.try_get::<String, _>(4).map_err(db)?,
            "balanceBefore": row.try_get::<String, _>(5).map_err(db)?,
            "balanceAfter": row.try_get::<String, _>(6).map_err(db)?,
        }));
    }
    Ok(out)
}

pub async fn audit_count(pool: &PgPool, tenant: &str) -> Result<i64, DiffError> {
    let sql = format!(
        "SELECT count(*) FROM {SCHEMA}.\"{AUDIT_TABLE}\" WHERE \"OrganisationId\" = $1::uuid"
    );
    sqlx::query_scalar::<_, i64>(&sql)
        .bind(tenant)
        .fetch_one(pool)
        .await
        .map_err(db)
}

fn db(error: sqlx::Error) -> DiffError {
    DiffError::Database(error.to_string())
}
