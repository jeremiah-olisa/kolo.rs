//! PostgreSQL period-control integration test.

use kolo_core::ports::PeriodStore;
use kolo_core::LedgerId;
use kolo_store_postgres::PostgresStore;
use uuid::Uuid;

#[tokio::test]
async fn ensure_is_idempotent_and_close_locks_the_period() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant = Uuid::now_v7().to_string();
    let organisation = Some(LedgerId::parse_dotnet_str(&tenant).expect("tenant GUID"));

    let months = store
        .ensure_future_periods(organisation, 2, "tester")
        .await
        .expect("ensure future");
    assert_eq!(months.len(), 3);

    // Idempotent: re-running does not duplicate or fail.
    store
        .ensure_future_periods(organisation, 0, "tester")
        .await
        .expect("ensure again");

    let (year, month) = months[0];
    assert!(!store
        .is_period_locked(organisation, year, month)
        .await
        .expect("locked before"));
    assert!(store
        .close_period(organisation, year, month, "closer")
        .await
        .expect("close"));
    assert!(store
        .is_period_locked(organisation, year, month)
        .await
        .expect("locked after"));
    assert!(!store
        .close_period(organisation, year, month, "closer")
        .await
        .expect("close again"));

    let row_count: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."AccountingPeriods"
           WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(&tenant)
    .fetch_one(store.pool())
    .await
    .expect("count periods");
    assert_eq!(row_count, 3);
}

#[tokio::test]
async fn invalid_month_is_rejected() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let error = store
        .ensure_period(None, 2026, 13, "tester")
        .await
        .expect_err("month 13");
    assert!(error.to_string().contains("month"));
}
