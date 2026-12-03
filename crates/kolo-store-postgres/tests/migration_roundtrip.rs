//! Migration round-trip: create a disposable database, apply all migrations,
//! verify the shape, drop it, and apply again.
//!
//! ```bash
//! KOLO_TEST_ADMIN_URL=postgres://postgres:pg@localhost:5432/postgres \
//!   cargo test -p kolo-store-postgres --test migration_roundtrip -- --ignored --nocapture
//! ```

use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

#[tokio::test]
#[ignore = "creates and drops a disposable database"]
async fn migrations_apply_drop_and_apply_again() {
    let Ok(admin_url) = std::env::var("KOLO_TEST_ADMIN_URL") else {
        eprintln!("skipping: KOLO_TEST_ADMIN_URL is not set");
        return;
    };
    let database = format!("kolo_mig_{}", Uuid::now_v7().simple());
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&admin_url)
        .await
        .expect("admin connect");

    sqlx::raw_sql(&format!("CREATE DATABASE \"{database}\""))
        .execute(&admin)
        .await
        .expect("create database");

    let url = replace_database(&admin_url, &database);
    for pass in 1..=2 {
        if pass == 2 {
            drop_schema(&url).await;
        }
        apply(&url).await;
        verify(&url).await;
    }

    sqlx::raw_sql(&format!("DROP DATABASE \"{database}\" WITH (FORCE)"))
        .execute(&admin)
        .await
        .expect("drop database");
    admin.close().await;
    eprintln!("migration round-trip: 2 passes on {database}");
}

async fn apply(url: &str) {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(url)
        .await
        .expect("connect");
    sqlx::raw_sql(include_str!("../../../migrations/postgres/0001_init.sql"))
        .execute(&pool)
        .await
        .expect("0001");
    sqlx::raw_sql(include_str!(
        "../../../migrations/postgres/0002_append_only_truncate_guards.sql"
    ))
    .execute(&pool)
    .await
    .expect("0002");
    sqlx::raw_sql(include_str!(
        "../../../migrations/postgres/0003_balance_snapshots.sql"
    ))
    .execute(&pool)
    .await
    .expect("0003");
    sqlx::raw_sql(include_str!(
        "../../../migrations/postgres/0004_read_indexes.sql"
    ))
    .execute(&pool)
    .await
    .expect("0004");
    pool.close().await;
}

async fn verify(url: &str) {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(url)
        .await
        .expect("connect");
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT tablename FROM pg_tables WHERE schemaname='finance' ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("tables");
    for required in [
        "Accounts",
        "Books",
        "JournalEntries",
        "JournalLines",
        "FinanceAuditEntries",
        "AccountingPeriods",
        "BalanceSnapshots",
    ] {
        assert!(
            tables.iter().any(|table| table == required),
            "missing {required}"
        );
    }
    let index: Option<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes WHERE schemaname='finance' \
         AND indexname='IX_JournalEntries_OrganisationId_SequenceNumber'",
    )
    .fetch_optional(&pool)
    .await
    .expect("index");
    assert!(index.unwrap().contains("UNIQUE"));
    pool.close().await;
}

async fn drop_schema(url: &str) {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(url)
        .await
        .expect("connect");
    sqlx::raw_sql("DROP SCHEMA IF EXISTS finance CASCADE")
        .execute(&pool)
        .await
        .expect("drop schema");
    pool.close().await;
}

fn replace_database(url: &str, database: &str) -> String {
    let (prefix, _) = url.rsplit_once('/').expect("url has database");
    format!("{prefix}/{database}")
}
