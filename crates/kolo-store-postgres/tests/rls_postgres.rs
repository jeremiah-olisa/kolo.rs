//! Row-Level Security (RLS) integration tests (`T-TEN-020..027`, `T-PERF-004`).
//!
//! Exercises `0005_rls_enable.sql` with the least-privilege `kolo_app` role
//! (non-owner, no `BYPASSRLS`). Run with:
//! ```bash
//! KOLO_RLS_ENABLED=true KOLO_RLS_DATABASE_URL=... cargo test -p kolo-store-postgres --test rls_postgres -- --ignored --test-threads=1
//! ```

mod support;

use kolo_core::ports::{JournalStore, LedgerAuditStore, LedgerReadStore, StaticHashKeyProvider};
use kolo_core::reads::{
    BalanceMode, BalanceQuery, JournalFilter, JournalPageRequest, JournalSortField, SortDirection,
};
use kolo_core::KoloError;
use kolo_store_postgres::{PostgresConfig, PostgresStore};

fn rls_db_url() -> Option<String> {
    std::env::var("KOLO_RLS_DATABASE_URL").ok()
}

#[tokio::test]
#[ignore = "requires KOLO_RLS_DATABASE_URL with 0005_rls_enable.sql applied"]
async fn t_ten_020_to_027_rls_enforces_isolation_and_fail_closed() {
    let _guard = support::serial().await;
    let Some(admin_url) = rls_db_url() else {
        eprintln!("skipping: KOLO_RLS_DATABASE_URL is not set");
        return;
    };

    // Admin connection (postgres) seeds two tenants and one system account, then connects as kolo_app.
    let admin_pool = sqlx::PgPool::connect(&admin_url).await.expect("admin pool");
    support::ensure_app_role(&admin_pool)
        .await
        .expect("ensure kolo_app");

    let tenant_a = support::TenantFixture::seed(&admin_pool).await;
    let tenant_b = support::TenantFixture::seed(&admin_pool).await;

    // Seed a shared system account (OrganisationId IS NULL).
    let sys_acc_id = support::new_uuid();
    let sys_code = format!("SYS-{}", &sys_acc_id[sys_acc_id.len() - 8..]);
    sqlx::query(
        r#"INSERT INTO finance."Accounts"
           ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
            "AllowNegativeBalance","AllowContraNormalPosting","CreatedAt","UpdatedAt","CreatedByUserId")
           VALUES ($1::uuid,$2,'System Header','Asset','NGN',NULL,true,true,true,now(),now(),'harness')"#,
    )
    .bind(&sys_acc_id)
    .bind(&sys_code)
    .execute(&admin_pool)
    .await
    .expect("seed system account");

    let app_url = support::app_role_url(&admin_url);
    let rls_cfg = PostgresConfig {
        rls_enabled: true,
        ..PostgresConfig::default()
    };
    let app_store = PostgresStore::connect_with_config(&app_url, "finance", rls_cfg)
        .await
        .expect("kolo_app connect in RLS mode");

    // Seed an entry for Tenant A through the RLS-enabled store.
    let entry_a = app_store
        .record_entry(tenant_a.posting("RLS-A-1", "50.00", 1), support::TEST_KEY)
        .await
        .expect("tenant A record_entry under RLS");

    // T-TEN-020: App filter REMOVED — raw SELECT * FROM JournalEntries as kolo_app scoped to Tenant B sees 0 rows!
    let mut tx_b = app_store.pool().begin().await.expect("tx_b");
    sqlx::query("SELECT set_config('kolo.organisation_id', $1, true)")
        .bind(&tenant_b.tenant_id)
        .execute(&mut *tx_b)
        .await
        .expect("set tenant B");
    let visible_to_b: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM finance."JournalEntries""#)
        .fetch_one(&mut *tx_b)
        .await
        .expect("count without app filter");
    assert_eq!(
        visible_to_b, 0,
        "T-TEN-020: RLS must hide Tenant A entries from Tenant B"
    );

    let visible_lines_to_b: i64 =
        sqlx::query_scalar(r#"SELECT COUNT(*) FROM finance."JournalLines""#)
            .fetch_one(&mut *tx_b)
            .await
            .expect("count lines without app filter");
    assert_eq!(
        visible_lines_to_b, 0,
        "T-TEN-020: RLS must hide Tenant A lines via EXISTS"
    );

    // T-TEN-021: App filter REMOVED — Tenant B tries to INSERT with OrganisationId = Tenant A -> 42501 RLS violation!
    let insert_err = sqlx::query(
        r#"INSERT INTO finance."JournalEntries"
           ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash",
            "Hash","SignatureVersion","IsReversal","BookId","OrganisationId","CreatedByUserId","CreatedAt","Source")
           VALUES ($1::uuid,now(),'FORGED','forged',99,'GENESIS',repeat('d',64),'v3',false,$2::uuid,$3::uuid,'u',now(),'api')"#,
    )
    .bind(support::new_uuid())
    .bind(&tenant_a.book_id)
    .bind(&tenant_a.tenant_id)
    .execute(&mut *tx_b)
    .await
    .expect_err("T-TEN-021: cross-tenant insert must violate RLS");
    assert!(
        matches!(insert_err, sqlx::Error::Database(ref db) if db.code().as_deref() == Some("42501")),
        "expected 42501 RLS violation, got {insert_err:?}"
    );
    tx_b.rollback().await.expect("rollback tx_b");

    // T-TEN-022: Tenant A reads system account (OrganisationId IS NULL) -> visible!
    let accounts_a = app_store
        .list_accounts(tenant_a.org, None)
        .await
        .expect("list_accounts in RLS mode");
    assert!(
        accounts_a.iter().any(|a| a.code == sys_code),
        "T-TEN-022: system account must be visible in RLS mode"
    );

    // T-TEN-023: Tenant A writes to system account -> refused when allow_system_accounts=false, allowed when true.
    let mut sys_req = tenant_a.posting("RLS-SYS-1", "10.00", 2);
    sys_req.lines[0].account_id = support::id(&sys_acc_id);
    let refused = app_store
        .record_entry(sys_req.clone(), support::TEST_KEY)
        .await
        .expect_err("system account posting must be refused by default");
    assert!(matches!(refused, KoloError::Validation(_)));
    sys_req.allow_system_accounts = true;
    app_store
        .record_entry(sys_req, support::TEST_KEY)
        .await
        .expect("T-TEN-023: system account posting allowed when opted in");

    // T-TEN-027: Unset kolo.organisation_id fails closed: only OrganisationId IS NULL rows are visible!
    let mut tx_unset = app_store.pool().begin().await.expect("tx_unset");
    sqlx::query("SELECT set_config('kolo.organisation_id', '', true)")
        .execute(&mut *tx_unset)
        .await
        .expect("clear tenant");
    let unset_entries: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM finance."JournalEntries""#)
        .fetch_one(&mut *tx_unset)
        .await
        .expect("count unset entries");
    assert_eq!(
        unset_entries, 0,
        "T-TEN-027: unset tenant must see 0 tenant entries"
    );
    let unset_tenant_accounts: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."Accounts" WHERE "OrganisationId" IS NOT NULL"#,
    )
    .fetch_one(&mut *tx_unset)
    .await
    .expect("count unset tenant accounts");
    assert_eq!(
        unset_tenant_accounts, 0,
        "T-TEN-027: unset tenant must see 0 tenant accounts"
    );
    let unset_sys_accounts: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."Accounts" WHERE "OrganisationId" IS NULL"#,
    )
    .fetch_one(&mut *tx_unset)
    .await
    .expect("count unset sys accounts");
    assert!(
        unset_sys_accounts >= 1,
        "T-TEN-027: system rows remain visible"
    );
    tx_unset.rollback().await.expect("rollback tx_unset");

    // Verify full read path in RLS mode for Tenant A.
    let bal = app_store
        .read_balance(BalanceQuery {
            organisation_id: tenant_a.org,
            book_id: Some(tenant_a.book),
            account_id: tenant_a.cash,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await
        .expect("read_balance in RLS mode");
    assert_eq!(bal.natural_balance.format_f8(), "50.00000000");

    let page = app_store
        .list_journal_entries(JournalPageRequest {
            filter: JournalFilter {
                organisation_id: tenant_a.org,
                ..JournalFilter::default()
            },
            sort: JournalSortField::SequenceNumber,
            direction: SortDirection::Ascending,
            page_size: 10,
            reference_cursor: None,
        })
        .await
        .expect("list_journal_entries in RLS mode");
    assert_eq!(page.total_count, 2);
    assert_eq!(page.items[0].id, entry_a.id);

    let audit = app_store
        .audit_integrity(
            tenant_a.org,
            &StaticHashKeyProvider::new(Some("dev-key".to_owned()), support::TEST_KEY.to_vec()),
        )
        .await
        .expect("audit_integrity in RLS mode");
    assert!(audit.ok(), "{audit:?}");

    // T-PERF-004: Verify EXPLAIN plan uses OrganisationId index under RLS.
    let mut tx_plan = app_store.pool().begin().await.expect("tx_plan");
    sqlx::query("SELECT set_config('kolo.organisation_id', $1, true)")
        .bind(&tenant_a.tenant_id)
        .execute(&mut *tx_plan)
        .await
        .unwrap();
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx_plan)
        .await
        .unwrap();
    let plan_rows: Vec<String> = sqlx::query_scalar(
        r#"EXPLAIN (COSTS OFF) SELECT "Id" FROM finance."JournalEntries" WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(&tenant_a.tenant_id)
    .fetch_all(&mut *tx_plan)
    .await
    .expect("explain");
    let plan = plan_rows.join("\n");
    assert!(
        plan.contains("Index") || plan.contains("Bitmap"),
        "T-PERF-004: expected index scan in plan:\n{plan}"
    );
    let _ = tx_plan.rollback().await;
}
