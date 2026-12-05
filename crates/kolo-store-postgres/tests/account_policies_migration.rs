//! `0007_account_policies.sql` migration evidence.
//!
//! ```bash
//! KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
//!   cargo test -p kolo-store-postgres --test account_policies_migration -- --test-threads=1
//! ```

use sqlx::postgres::PgPool;
use sqlx::PgPool as Pool;
use uuid::Uuid;

async fn connect() -> Option<(PgPool, String)> {
    let url = std::env::var("KOLO_TEST_DATABASE_URL").ok()?;
    let pool = Pool::connect(&url).await.expect("connect");
    Some((pool, url))
}

#[tokio::test]
async fn t_ap_migration_columns_defaults_and_old_binary_survive() {
    let Some((pool, _)) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let id = Uuid::now_v7().to_string();

    // An "old binary" insert uses only the pre-0007 column list.
    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."Accounts"
           ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
            "AllowNegativeBalance","AllowContraNormalPosting","MinimumBalance",
            "CreatedAt","UpdatedAt")
           VALUES ('{id}','LEGACY-{id}','Legacy','Asset','NGN','{tenant}',false,
                   false,false,NULL,now(),now())"#
    ))
    .execute(&pool)
    .await
    .expect("old-column insert survives 0007");

    let row: (Option<String>, Option<String>, Option<String>, String) = sqlx::query_as(
        r#"SELECT "MaximumBalance"::text, "MinimumTransactionAmount"::text,
                  "MaximumTransactionAmount"::text, "AllowedPostingSides"
           FROM finance."Accounts" WHERE "Id" = $1::uuid"#,
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("old-column select");
    assert_eq!(row, (None, None, None, "Both".to_owned()));

    let columns: Vec<(String, String, Option<String>)> = sqlx::query_as(
        r#"SELECT column_name, is_nullable, column_default
           FROM information_schema.columns
           WHERE table_schema='finance' AND table_name='Accounts'
             AND column_name IN ('MaximumBalance','MinimumTransactionAmount',
                                 'MaximumTransactionAmount','AllowedPostingSides')
           ORDER BY column_name"#,
    )
    .fetch_all(&pool)
    .await
    .expect("information_schema");
    assert_eq!(columns.len(), 4);
    assert!(columns
        .iter()
        .all(|(_, nullable, _)| nullable == "YES" || nullable == "NO"));
    let sides = columns
        .iter()
        .find(|(name, _, _)| name == "AllowedPostingSides")
        .expect("sides column");
    assert_eq!(sides.1, "NO");
    assert!(sides.2.as_deref().unwrap_or_default().contains("Both"));

    // Re-applying the migration is an idempotent no-op.
    sqlx::raw_sql(include_str!("../migrations/0007_account_policies.sql"))
        .execute(&pool)
        .await
        .expect("0007 re-apply is idempotent");

    sqlx::query(r#"DELETE FROM finance."Accounts" WHERE "Id" = $1::uuid"#)
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleanup");
}

#[tokio::test]
async fn t_ap_migration_existing_row_gains_defaults() {
    let Some((pool, _)) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let table = format!("Accounts_pre_0007_{}", Uuid::now_v7().simple());
    let full = format!("finance.\"{table}\"");

    sqlx::raw_sql(&format!(
        r#"CREATE TABLE {full} (
               "Id" uuid PRIMARY KEY,
               "Code" varchar(50) NOT NULL,
               "MinimumBalance" numeric(20,8)
           );
           INSERT INTO {full} ("Id","Code","MinimumBalance")
           VALUES ('{id}','OLD',100.00);"#,
        id = Uuid::now_v7()
    ))
    .execute(&pool)
    .await
    .expect("pre-0007 table");

    let migration = include_str!("../migrations/0007_account_policies.sql")
        .replace("finance.\"Accounts\"", &full);
    for _ in 0..2 {
        sqlx::raw_sql(&migration)
            .execute(&pool)
            .await
            .expect("apply 0007 to pre-existing shape");
    }

    let row: (Option<String>, Option<String>, Option<String>, String) = sqlx::query_as(&format!(
        r#"SELECT "MaximumBalance"::text, "MinimumTransactionAmount"::text,
                  "MaximumTransactionAmount"::text, "AllowedPostingSides"
           FROM {full}"#
    ))
    .fetch_one(&pool)
    .await
    .expect("pre-existing row");
    assert_eq!(row, (None, None, None, "Both".to_owned()));

    let constraints: Vec<String> = sqlx::query_scalar(
        r#"SELECT conname FROM pg_constraint
           WHERE conrelid = $1::regclass ORDER BY conname"#,
    )
    .bind(&full)
    .fetch_all(&pool)
    .await
    .expect("constraints");
    for expected in [
        "CK_Accounts_AllowedPostingSides",
        "CK_Accounts_TransactionAmountBounds",
        "CK_Accounts_BalanceBounds",
    ] {
        assert!(
            constraints.iter().any(|name| name == expected),
            "{expected}"
        );
    }

    sqlx::raw_sql(&format!("DROP TABLE {full}"))
        .execute(&pool)
        .await
        .expect("cleanup");
}
