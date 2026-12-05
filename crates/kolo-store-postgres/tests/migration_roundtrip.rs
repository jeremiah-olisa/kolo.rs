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
    sqlx::raw_sql(include_str!("../migrations/0001_init.sql"))
        .execute(&pool)
        .await
        .expect("0001");
    sqlx::raw_sql(include_str!(
        "../migrations/0002_append_only_truncate_guards.sql"
    ))
    .execute(&pool)
    .await
    .expect("0002");
    sqlx::raw_sql(include_str!("../migrations/0003_balance_snapshots.sql"))
        .execute(&pool)
        .await
        .expect("0003");
    sqlx::raw_sql(include_str!("../migrations/0004_read_indexes.sql"))
        .execute(&pool)
        .await
        .expect("0004");
    sqlx::raw_sql(include_str!("../migrations/0007_account_policies.sql"))
        .execute(&pool)
        .await
        .expect("0007");
    sqlx::raw_sql(include_str!("../migrations/0008_account_path.sql"))
        .execute(&pool)
        .await
        .expect("0008");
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

    type ExpectedColumn<'a> = (&'a str, &'a str, &'a str);
    type ExpectedTable<'a> = (&'a str, &'a [ExpectedColumn<'a>]);

    let expected_schema: &[ExpectedTable<'_>] = &[
        (
            "Accounts",
            &[
                ("Id", "uuid", "NO"),
                ("Code", "varchar", "NO"),
                ("Name", "varchar", "NO"),
                ("Type", "varchar", "NO"),
                ("Currency", "varchar", "NO"),
                ("OrganisationId", "uuid", "YES"),
                ("IsSystem", "bool", "NO"),
                ("AllowNegativeBalance", "bool", "NO"),
                ("CreatedAt", "timestamptz", "NO"),
                ("UpdatedAt", "timestamptz", "NO"),
                ("CreatedByUserId", "varchar", "YES"),
                ("UpdatedByUserId", "varchar", "YES"),
                ("RowVersion", "bytea", "NO"),
                ("MetadataJson", "jsonb", "YES"),
                ("ParentAccountId", "uuid", "YES"),
                ("AllowContraNormalPosting", "bool", "NO"),
                ("MinimumBalance", "numeric", "YES"),
                ("MaximumBalance", "numeric", "YES"),
                ("MinimumTransactionAmount", "numeric", "YES"),
                ("MaximumTransactionAmount", "numeric", "YES"),
                ("AllowedPostingSides", "varchar", "NO"),
                ("Path", "text", "YES"),
            ],
        ),
        (
            "Books",
            &[
                ("Id", "uuid", "NO"),
                ("Name", "varchar", "NO"),
                ("Code", "varchar", "NO"),
                ("Description", "varchar", "YES"),
                ("DefaultCurrencyCode", "varchar", "NO"),
                ("Type", "varchar", "NO"),
                ("OrganisationId", "uuid", "YES"),
                ("IsActive", "bool", "NO"),
                ("CreatedAt", "timestamptz", "NO"),
                ("UpdatedAt", "timestamptz", "YES"),
                ("CreatedByUserId", "text", "YES"),
                ("RowVersion", "bytea", "NO"),
            ],
        ),
        (
            "JournalEntries",
            &[
                ("Id", "uuid", "NO"),
                ("EntryDate", "timestamptz", "NO"),
                ("Reference", "varchar", "NO"),
                ("Description", "varchar", "NO"),
                ("SequenceNumber", "int8", "NO"),
                ("PreviousHash", "varchar", "NO"),
                ("Hash", "varchar", "NO"),
                ("SignatureVersion", "varchar", "NO"),
                ("IsReversal", "bool", "NO"),
                ("BookId", "uuid", "NO"),
                ("ReversedEntryId", "uuid", "YES"),
                ("ReversalReason", "varchar", "YES"),
                ("Source", "varchar", "NO"),
                ("CreatedByUserId", "varchar", "NO"),
                ("CreatedByUserName", "varchar", "YES"),
                ("CorrelationId", "varchar", "YES"),
                ("RequestIp", "varchar", "YES"),
                ("UserAgent", "varchar", "YES"),
                ("Metadata", "jsonb", "YES"),
                ("CreatedAt", "timestamptz", "NO"),
                ("ApprovedByUserId", "varchar", "YES"),
                ("ApprovedAt", "timestamptz", "YES"),
                ("RowVersion", "bytea", "NO"),
                ("KeyId", "varchar", "YES"),
                ("OrganisationId", "uuid", "YES"),
            ],
        ),
        (
            "JournalLines",
            &[
                ("Id", "uuid", "NO"),
                ("JournalEntryId", "uuid", "NO"),
                ("AccountId", "uuid", "NO"),
                ("Amount", "numeric", "NO"),
                ("EntryType", "varchar", "NO"),
                ("Currency", "varchar", "NO"),
                ("Description", "varchar", "YES"),
                ("CreatedByUserId", "varchar", "YES"),
                ("BalanceBefore", "numeric", "NO"),
                ("BalanceAfter", "numeric", "NO"),
                ("RowVersion", "bytea", "NO"),
                ("MetadataJson", "jsonb", "YES"),
            ],
        ),
        (
            "AccountingPeriods",
            &[
                ("Id", "uuid", "NO"),
                ("Year", "int4", "NO"),
                ("Month", "int4", "NO"),
                ("PeriodStart", "timestamptz", "NO"),
                ("PeriodEnd", "timestamptz", "NO"),
                ("IsLocked", "bool", "NO"),
                ("LockedAt", "timestamptz", "YES"),
                ("LockedByUserId", "varchar", "YES"),
                ("CreatedByUserId", "varchar", "YES"),
                ("CreatedAt", "timestamptz", "NO"),
                ("UpdatedAt", "timestamptz", "NO"),
                ("RowVersion", "bytea", "NO"),
                ("OrganisationId", "uuid", "YES"),
            ],
        ),
        (
            "FinanceAuditEntries",
            &[
                ("Id", "uuid", "NO"),
                ("TableName", "varchar", "NO"),
                ("OperationType", "varchar", "NO"),
                ("RecordId", "varchar", "NO"),
                ("BeforeSnapshot", "jsonb", "YES"),
                ("AfterSnapshot", "jsonb", "YES"),
                ("ChangedBy", "varchar", "NO"),
                ("ChangedByIp", "varchar", "YES"),
                ("ChangedAt", "timestamptz", "NO"),
                ("Description", "varchar", "YES"),
                ("Hash", "varchar", "NO"),
                ("PreviousAuditEntryHash", "varchar", "NO"),
                ("RowVersion", "bytea", "NO"),
                ("SequenceNumber", "int8", "YES"),
                ("OrganisationId", "uuid", "YES"),
            ],
        ),
        (
            "BalanceSnapshots",
            &[
                ("Id", "int8", "NO"),
                ("OrganisationId", "uuid", "YES"),
                ("BookId", "uuid", "NO"),
                ("AccountId", "uuid", "NO"),
                ("ThroughSequenceNumber", "int8", "NO"),
                ("NetDebitPositive", "numeric", "NO"),
                ("ChainHash", "varchar", "NO"),
                ("CreatedAt", "timestamptz", "NO"),
            ],
        ),
    ];

    for (table_name, expected_cols) in expected_schema {
        assert!(
            tables.iter().any(|t| t == table_name),
            "missing table {table_name}"
        );
        let actual_cols: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT column_name, udt_name, is_nullable \
             FROM information_schema.columns \
             WHERE table_schema = 'finance' AND table_name = $1 \
             ORDER BY ordinal_position",
        )
        .bind(table_name)
        .fetch_all(&pool)
        .await
        .expect("columns");

        let expected: Vec<(String, String, String)> = expected_cols
            .iter()
            .map(|(c, u, n)| ((*c).to_owned(), (*u).to_owned(), (*n).to_owned()))
            .collect();
        assert_eq!(
            actual_cols, expected,
            "column mismatch for table {table_name}"
        );
    }

    let expected_indexes: &[(&str, bool)] = &[
        ("IX_JournalEntries_OrganisationId_Reference", true),
        ("IX_JournalEntries_OrganisationId_SequenceNumber", true),
        ("IX_Accounts_OrganisationId_Code", true),
        ("IX_Books_OrganisationId_Code", true),
        ("IX_AccountingPeriods_OrganisationId_Year_Month", true),
        ("IX_BalanceSnapshots_Lookup", false),
        ("IX_Accounts_Path", false),
    ];

    for (index_name, expect_unique) in expected_indexes {
        let indexdef: Option<String> = sqlx::query_scalar(
            "SELECT indexdef FROM pg_indexes WHERE schemaname = 'finance' AND indexname = $1",
        )
        .bind(index_name)
        .fetch_optional(&pool)
        .await
        .expect("index");
        let indexdef = indexdef.unwrap_or_else(|| panic!("missing index {index_name}"));
        if *expect_unique {
            assert!(
                indexdef.contains("UNIQUE"),
                "expected UNIQUE index for {index_name}, got: {indexdef}"
            );
        }
    }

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
