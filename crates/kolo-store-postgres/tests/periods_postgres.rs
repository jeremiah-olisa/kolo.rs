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

/// C# `IsPeriodLocked_TenantScopedPeriod_IsNotLockedForAnotherTenant`: a
/// tenant's own lock is exclusive, a legacy null-organisation lock is visible
/// to every tenant.
#[tokio::test]
async fn t_s02_b06_legacy_null_period_applies_to_every_tenant() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    let a = Some(LedgerId::parse_dotnet_str(&tenant_a).expect("tenant A"));
    let b = Some(LedgerId::parse_dotnet_str(&tenant_b).expect("tenant B"));
    clear_period(store.pool(), 2099, 9).await;
    clear_period(store.pool(), 2099, 8).await;
    insert_period(store.pool(), Some(&tenant_a), 2099, 9, true).await;
    insert_period(store.pool(), None, 2099, 8, true).await;

    assert!(store.is_period_locked(a, 2099, 9).await.expect("A Sep"));
    assert!(store.is_period_locked(a, 2099, 8).await.expect("A Aug"));
    assert!(
        !store.is_period_locked(b, 2099, 9).await.expect("B Sep"),
        "tenant A's period must not lock tenant B"
    );
    assert!(
        store.is_period_locked(b, 2099, 8).await.expect("B Aug"),
        "a legacy null-organisation period is visible to every tenant"
    );
}

/// C# `LockPeriod_LegacyGlobalPeriod_IsLockedForEveryTenant`: locking a month
/// that only has a legacy row updates it in place and never rewrites its
/// organisation.
#[tokio::test]
async fn t_s02_b06_lock_legacy_period_in_place() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    let a = Some(LedgerId::parse_dotnet_str(&tenant_a).expect("tenant A"));
    let b = Some(LedgerId::parse_dotnet_str(&tenant_b).expect("tenant B"));
    clear_period(store.pool(), 2099, 7).await;
    insert_period(store.pool(), None, 2099, 7, false).await;

    assert!(store
        .close_period(a, 2099, 7, "closer")
        .await
        .expect("close"));
    assert!(store.is_period_locked(b, 2099, 7).await.expect("B sees it"));
    let rows: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."AccountingPeriods"
           WHERE "Year" = 2099 AND "Month" = 7 AND "OrganisationId" IS NULL"#,
    )
    .fetch_one(store.pool())
    .await
    .expect("legacy row count");
    assert_eq!(rows, 1, "the legacy row must be locked in place");
}

/// C# `UnlockPeriod_OtherTenantsPeriod_LeavesItLocked`: the owned row wins and
/// the other tenant's row stays locked.
#[tokio::test]
async fn t_s02_b06_unlock_only_touches_the_callers_period() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    let a = Some(LedgerId::parse_dotnet_str(&tenant_a).expect("tenant A"));
    let b = Some(LedgerId::parse_dotnet_str(&tenant_b).expect("tenant B"));
    clear_period(store.pool(), 2099, 6).await;
    insert_period(store.pool(), Some(&tenant_a), 2099, 6, true).await;
    insert_period(store.pool(), Some(&tenant_b), 2099, 6, true).await;

    assert!(store
        .set_period_locked(b, 2099, 6, false, "unlocker")
        .await
        .expect("unlock B"));
    assert!(store.is_period_locked(a, 2099, 6).await.expect("A stays"));
    assert!(!store.is_period_locked(b, 2099, 6).await.expect("B opens"));
}

async fn clear_period(pool: &sqlx::PgPool, year: i32, month: i32) {
    sqlx::query(
        r#"DELETE FROM finance."AccountingPeriods" WHERE "Year" = $1::int AND "Month" = $2::int"#,
    )
    .bind(year)
    .bind(month)
    .execute(pool)
    .await
    .expect("clear period");
}

async fn insert_period(
    pool: &sqlx::PgPool,
    organisation: Option<&str>,
    year: i32,
    month: i32,
    locked: bool,
) {
    sqlx::query(
        r#"INSERT INTO finance."AccountingPeriods"
           ("Id","Year","Month","PeriodStart","PeriodEnd","IsLocked",
            "CreatedAt","UpdatedAt","OrganisationId")
           VALUES ($1::uuid,$2::int,$3::int,
                   make_timestamptz($2::int,$3::int,1,0,0,0,'UTC'),
                   make_timestamptz($2::int,$3::int,1,0,0,0,'UTC') + interval '1 month',
                   $4,now(),now(),$5::uuid)"#,
    )
    .bind(Uuid::now_v7().to_string())
    .bind(year)
    .bind(month)
    .bind(locked)
    .bind(organisation)
    .execute(pool)
    .await
    .expect("seed period");
}
