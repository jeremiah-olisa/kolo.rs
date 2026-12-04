//! Database invariant tests (`T-DB-001..009`, `T-DB-012..014`).

mod support;

use kolo_core::ports::JournalStore;
use kolo_core::KoloError;
use kolo_store_postgres::{PostgresConfig, PostgresStore};
use sqlx::Row;

#[tokio::test]
async fn t_db_001_to_009_append_only_and_least_privilege_via_psql() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let admin_store = PostgresStore::connect(&url, "finance")
        .await
        .expect("admin connect");
    support::ensure_app_role(admin_store.pool())
        .await
        .expect("ensure kolo_app");

    let fixture = support::TenantFixture::seed(admin_store.pool()).await;
    admin_store
        .record_entry(fixture.posting("DB-INV-1", "10.00", 1), support::TEST_KEY)
        .await
        .expect("seed entry");

    let app_url = support::app_role_url(&url);
    // Inside docker container, localhost:5439 is localhost:5432.
    let docker_app_url = app_url.replace(":5439/", ":5432/");
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sql/append_only.sql");
    let (_ok, stdout, stderr) = support::run_psql_file(&docker_app_url, script);

    // T-DB-001..004, 006: triggers reject UPDATE/DELETE/TRUNCATE/UPSERT.
    assert!(
        stderr.to_lowercase().contains("immutable") || stderr.to_lowercase().contains("cannot"),
        "expected immutable trigger rejection in stderr:\n{stderr}"
    );
    // T-DB-007..008: app role has no DDL / cannot disable triggers.
    assert!(
        stderr.contains("must be owner") || stderr.contains("permission denied"),
        "expected least-privilege rejection in stderr:\n{stderr}"
    );
    // T-DB-005: UPDATE WHERE false succeeds as 0-row no-op.
    assert!(
        stdout.contains("UPDATE 0"),
        "expected UPDATE 0 negative control in stdout:\n{stdout}"
    );
    // T-DB-009: current_user is kolo_app and never tableowner.
    assert!(
        stdout.contains("kolo_app") && !stdout.contains("kolo_app   | kolo_app"),
        "expected kolo_app not to be tableowner:\n{stdout}"
    );

    // Also verify directly as kolo_app pool that UPDATE/DELETE/TRUNCATE fail.
    let app_store = PostgresStore::connect(&app_url, "finance")
        .await
        .expect("app role connect");
    let upd_err = sqlx::query(
        r#"UPDATE finance."JournalEntries" SET "Description" = 'x' WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(&fixture.tenant_id)
    .execute(app_store.pool())
    .await
    .expect_err("T-DB-001 update must fail");
    assert!(upd_err.to_string().to_lowercase().contains("immutable"));

    let del_err =
        sqlx::query(r#"DELETE FROM finance."JournalEntries" WHERE "OrganisationId" = $1::uuid"#)
            .bind(&fixture.tenant_id)
            .execute(app_store.pool())
            .await
            .expect_err("T-DB-002 delete must fail");
    assert!(del_err.to_string().to_lowercase().contains("immutable"));

    let trunc_err = sqlx::query(r#"TRUNCATE TABLE finance."JournalEntries""#)
        .execute(app_store.pool())
        .await
        .expect_err("T-DB-003 truncate must fail");
    assert!(
        trunc_err.to_string().to_lowercase().contains("truncate")
            || trunc_err
                .to_string()
                .to_lowercase()
                .contains("must be owner")
            || trunc_err
                .to_string()
                .to_lowercase()
                .contains("permission denied")
    );
}

#[tokio::test]
async fn t_db_012_hostile_schema_names_rejected_before_sql() {
    let url = support::test_db_url()
        .unwrap_or_else(|| "postgres://postgres:postgres@localhost:5439/kolo_test".to_owned());
    let long_schema = "a".repeat(64);
    for bad in ["public; DROP", "x\"y", "UPPER", "1bad", &long_schema] {
        let err = PostgresStore::connect(&url, bad)
            .await
            .expect_err("hostile schema must be rejected");
        assert!(
            matches!(err, KoloError::Config(_)),
            "expected Config error for {bad:?}, got {err:?}"
        );
    }
}

#[tokio::test]
async fn t_db_013_search_path_pinned_after_connection_kill() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        max_connections: 1,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;

    let row = sqlx::query("SELECT pg_backend_pid(), current_setting('search_path')")
        .fetch_one(store.pool())
        .await
        .expect("initial query");
    let pid: i32 = row.get(0);
    let sp: String = row.get(1);
    assert_eq!(sp, "finance, public");

    // Terminate the backend from a separate connection so the pool must reconnect.
    let admin = PostgresStore::connect(&url, "finance")
        .await
        .expect("admin");
    let _ = sqlx::query("SELECT pg_terminate_backend($1)")
        .bind(pid)
        .execute(admin.pool())
        .await;

    // Next query on the 1-connection pool reconnects and runs after_connect.
    let row2 = sqlx::query("SHOW search_path")
        .fetch_one(store.pool())
        .await
        .expect("reconnected query");
    let sp2: String = row2.get(0);
    assert_eq!(sp2, "finance, public");
}

#[tokio::test]
async fn t_db_014_boot_refuses_rls_mode_mismatch() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    // Default DB has RLS disabled; booting with rls_enabled=true must fail fast.
    let cfg = PostgresConfig {
        rls_enabled: true,
        ..PostgresConfig::default()
    };
    let err = PostgresStore::connect_with_config(&url, "finance", cfg)
        .await
        .expect_err("RLS mismatch must refuse boot");
    assert!(
        matches!(err, KoloError::Config(_)),
        "expected Config error, got {err:?}"
    );
    assert!(err.to_string().contains("RLS mode mismatch"));
}
