//! Materialised account-path checks (`0008_account_path.sql`, ACW3.7).
//!
//! ```bash
//! KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
//!   cargo test -p kolo-store-postgres --test account_path_postgres -- --test-threads=1
//! ```

use std::sync::OnceLock;

use kolo_core::ports::{KoloStore, LedgerReadStore};
use kolo_core::records::{AccountPostingSides, AccountType, NewAccount};
use kolo_core::{KoloError, LedgerId};
use kolo_store_postgres::PostgresStore;
use uuid::Uuid;

static DB_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

async fn serial() -> tokio::sync::MutexGuard<'static, ()> {
    DB_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

async fn connect() -> Option<PostgresStore> {
    let url = std::env::var("KOLO_TEST_DATABASE_URL").ok()?;
    Some(
        PostgresStore::connect(&url, "finance")
            .await
            .expect("connect to KOLO_TEST_DATABASE_URL"),
    )
}

fn org() -> String {
    Uuid::now_v7().to_string()
}

fn new_account(organisation: &str, code: &str, parent: Option<LedgerId>) -> NewAccount {
    NewAccount {
        id: LedgerId::from_bytes(*Uuid::now_v7().as_bytes()),
        organisation_id: Some(LedgerId::parse_dotnet_str(organisation).expect("org id")),
        code: code.to_owned(),
        name: code.to_owned(),
        account_type: AccountType::Asset,
        created_by_user_id: Some("harness".to_owned()),
        currency: "NGN".to_owned(),
        parent_account_id: parent,
        metadata_json: None,
        allow_negative_balance: false,
        allow_contra_normal_posting: false,
        minimum_balance: None,
        maximum_balance: None,
        minimum_transaction_amount: None,
        maximum_transaction_amount: None,
        allowed_posting_sides: AccountPostingSides::Both,
    }
}

async fn create(
    store: &PostgresStore,
    organisation: &str,
    code: &str,
    parent: Option<LedgerId>,
) -> (LedgerId, Option<String>) {
    let account = store
        .create_account(new_account(organisation, code, parent))
        .await
        .expect("create account");
    (account.id, account.path)
}

async fn path_of(
    store: &PostgresStore,
    organisation: &str,
    account_id: LedgerId,
) -> Option<String> {
    let organisation_id = LedgerId::parse_dotnet_str(organisation).expect("org id");
    store
        .list_accounts(Some(organisation_id), None)
        .await
        .expect("list accounts")
        .into_iter()
        .find(|row| row.id == account_id)
        .expect("account listed")
        .path
}

async fn cleanup(store: &PostgresStore, organisation: &str) {
    sqlx::query(r#"DELETE FROM finance."Accounts" WHERE "OrganisationId" = $1::uuid"#)
        .bind(organisation)
        .execute(store.pool())
        .await
        .expect("cleanup accounts");
}

#[tokio::test]
async fn root_child_grandchild_paths_are_derived() {
    let _guard = serial().await;
    let Some(store) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let organisation = org();

    let (root, root_path) = create(&store, &organisation, "1000", None).await;
    assert_eq!(root_path.as_deref(), Some("/1000/"));
    let (child, child_path) = create(&store, &organisation, "1100", Some(root)).await;
    assert_eq!(child_path.as_deref(), Some("/1000/1100/"));
    let (grandchild, grandchild_path) = create(&store, &organisation, "1110", Some(child)).await;
    assert_eq!(grandchild_path.as_deref(), Some("/1000/1100/1110/"));
    assert_eq!(
        path_of(&store, &organisation, grandchild).await.as_deref(),
        Some("/1000/1100/1110/")
    );

    cleanup(&store, &organisation).await;
}

#[tokio::test]
async fn reparent_recomputes_the_whole_subtree() {
    let _guard = serial().await;
    let Some(store) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let organisation = org();

    let (root, _) = create(&store, &organisation, "2000", None).await;
    let (branch, _) = create(&store, &organisation, "2100", Some(root)).await;
    let (leaf, _) = create(&store, &organisation, "2110", Some(branch)).await;
    let (other, _) = create(&store, &organisation, "3000", None).await;

    store
        .update_account(
            branch,
            Some(LedgerId::parse_dotnet_str(&organisation).unwrap()),
            kolo_core::ports::AccountPolicyUpdate {
                parent_account_id: Some(Some(other)),
                ..Default::default()
            },
            Some("harness".to_owned()),
        )
        .await
        .expect("reparent branch");

    assert_eq!(
        path_of(&store, &organisation, branch).await.as_deref(),
        Some("/3000/2100/")
    );
    assert_eq!(
        path_of(&store, &organisation, leaf).await.as_deref(),
        Some("/3000/2100/2110/")
    );
    assert_eq!(
        path_of(&store, &organisation, root).await.as_deref(),
        Some("/2000/")
    );

    cleanup(&store, &organisation).await;
}

#[tokio::test]
async fn code_change_recomputes_the_whole_subtree() {
    let _guard = serial().await;
    let Some(store) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let organisation = org();

    let (root, _) = create(&store, &organisation, "4000", None).await;
    let (child, _) = create(&store, &organisation, "4100", Some(root)).await;
    let (leaf, _) = create(&store, &organisation, "4110", Some(child)).await;

    store
        .update_account(
            child,
            Some(LedgerId::parse_dotnet_str(&organisation).unwrap()),
            kolo_core::ports::AccountPolicyUpdate {
                code: Some("4500".to_owned()),
                ..Default::default()
            },
            Some("harness".to_owned()),
        )
        .await
        .expect("change code");

    assert_eq!(
        path_of(&store, &organisation, child).await.as_deref(),
        Some("/4000/4500/")
    );
    assert_eq!(
        path_of(&store, &organisation, leaf).await.as_deref(),
        Some("/4000/4500/4110/")
    );

    cleanup(&store, &organisation).await;
}

#[tokio::test]
async fn cycles_are_rejected_with_zero_writes() {
    let _guard = serial().await;
    let Some(store) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let organisation = org();
    let org_id = Some(LedgerId::parse_dotnet_str(&organisation).unwrap());

    let (root, _) = create(&store, &organisation, "5000", None).await;
    let (child, _) = create(&store, &organisation, "5100", Some(root)).await;
    let (leaf, _) = create(&store, &organisation, "5110", Some(child)).await;

    let self_error = store
        .update_account(
            root,
            org_id,
            kolo_core::ports::AccountPolicyUpdate {
                parent_account_id: Some(Some(root)),
                ..Default::default()
            },
            Some("harness".to_owned()),
        )
        .await
        .expect_err("self-parent must be rejected");
    assert!(matches!(self_error, KoloError::Validation(_)));

    let descendant_error = store
        .update_account(
            root,
            org_id,
            kolo_core::ports::AccountPolicyUpdate {
                parent_account_id: Some(Some(leaf)),
                ..Default::default()
            },
            Some("harness".to_owned()),
        )
        .await
        .expect_err("descendant parent must be rejected");
    assert!(matches!(descendant_error, KoloError::Validation(_)));

    assert_eq!(
        path_of(&store, &organisation, root).await.as_deref(),
        Some("/5000/")
    );
    assert_eq!(
        path_of(&store, &organisation, leaf).await.as_deref(),
        Some("/5000/5100/5110/")
    );
    let parent: Option<String> = sqlx::query_scalar(
        r#"SELECT "ParentAccountId"::text FROM finance."Accounts" WHERE "Id" = $1::uuid"#,
    )
    .bind(root.to_string())
    .fetch_one(store.pool())
    .await
    .expect("parent unchanged");
    assert_eq!(parent, None);

    cleanup(&store, &organisation).await;
}

#[tokio::test]
async fn legacy_null_parent_path_is_backfilled_before_create() {
    let _guard = serial().await;
    let Some(store) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let organisation = org();
    let parent_id = Uuid::now_v7().to_string();

    // A pre-0008 row: no "Path" column value.
    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."Accounts"
           ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
            "AllowNegativeBalance","CreatedAt","UpdatedAt")
           VALUES ('{parent_id}','6000','Legacy','Asset','NGN','{organisation}',false,
                   false,now(),now())"#
    ))
    .execute(store.pool())
    .await
    .expect("legacy parent");

    let parent = LedgerId::parse_dotnet_str(&parent_id).expect("parent id");
    let (child, child_path) = create(&store, &organisation, "6100", Some(parent)).await;
    assert_eq!(child_path.as_deref(), Some("/6000/6100/"));
    assert_eq!(
        path_of(&store, &organisation, parent).await.as_deref(),
        Some("/6000/")
    );
    let _ = child;

    cleanup(&store, &organisation).await;
}

#[tokio::test]
async fn prefix_query_uses_the_path_index() {
    let _guard = serial().await;
    let Some(store) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let organisation = org();
    let (root, _) = create(&store, &organisation, "7000", None).await;
    create(&store, &organisation, "7100", Some(root)).await;

    let mut tx = store.pool().begin().await.expect("begin");
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .expect("disable seqscan");
    let plan: serde_json::Value = sqlx::query_scalar(
        r#"EXPLAIN (FORMAT JSON)
           SELECT "Id" FROM finance."Accounts" WHERE "Path" LIKE '/7000/%'"#,
    )
    .fetch_one(&mut *tx)
    .await
    .expect("explain");
    let text = plan.to_string();
    assert!(
        text.contains("IX_Accounts_Path"),
        "prefix filter must use the path index: {text}"
    );
    tx.rollback().await.expect("rollback");

    cleanup(&store, &organisation).await;
}

#[tokio::test]
async fn migration_backfills_legacy_rows_and_is_idempotent() {
    let _guard = serial().await;
    let Some(store) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let organisation = org();
    let root = Uuid::now_v7().to_string();
    let child = Uuid::now_v7().to_string();
    let grandchild = Uuid::now_v7().to_string();

    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."Accounts"
           ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
            "AllowNegativeBalance","ParentAccountId","CreatedAt","UpdatedAt")
           VALUES
           ('{root}','8000','Root','Asset','NGN','{organisation}',false,false,NULL,now(),now()),
           ('{child}','8100','Child','Asset','NGN','{organisation}',false,false,'{root}',now(),now()),
           ('{grandchild}','8110','Leaf','Asset','NGN','{organisation}',false,false,'{child}',now(),now())"#
    ))
    .execute(store.pool())
    .await
    .expect("legacy rows");

    let migration = include_str!("../migrations/0008_account_path.sql");
    for _ in 0..2 {
        sqlx::raw_sql(migration)
            .execute(store.pool())
            .await
            .expect("0008 backfill is idempotent");
    }

    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        r#"SELECT "Id"::text, "Path" FROM finance."Accounts"
           WHERE "OrganisationId" = $1::uuid ORDER BY "Code""#,
    )
    .bind(&organisation)
    .fetch_all(store.pool())
    .await
    .expect("backfilled rows");
    assert_eq!(
        rows,
        vec![
            (root, Some("/8000/".to_owned())),
            (child, Some("/8000/8100/".to_owned())),
            (grandchild, Some("/8000/8100/8110/".to_owned())),
        ]
    );

    // Deeper than the guard: depth 32 is the last backfilled level.
    cleanup(&store, &organisation).await;
}

#[tokio::test]
async fn migration_depth_guard_stops_at_32_levels() {
    let _guard = serial().await;
    let Some(store) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let organisation = org();
    let mut parent: Option<String> = None;
    let mut ids = Vec::new();
    for level in 0..34 {
        let id = Uuid::now_v7().to_string();
        let parent_sql = match parent.as_deref() {
            Some(parent) => format!("'{parent}'::uuid"),
            None => "NULL".to_owned(),
        };
        sqlx::raw_sql(&format!(
            r#"INSERT INTO finance."Accounts"
               ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
                "AllowNegativeBalance","ParentAccountId","CreatedAt","UpdatedAt")
               VALUES ('{id}','D{level:02}','Level {level}','Asset','NGN','{organisation}',
                       false,false,{parent_sql},now(),now())"#
        ))
        .execute(store.pool())
        .await
        .expect("insert chain row");
        ids.push(id.clone());
        parent = Some(id);
    }

    sqlx::raw_sql(include_str!("../migrations/0008_account_path.sql"))
        .execute(store.pool())
        .await
        .expect("apply 0008");

    let with_path: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM finance."Accounts"
           WHERE "OrganisationId" = $1::uuid AND "Path" IS NOT NULL"#,
    )
    .bind(&organisation)
    .fetch_one(store.pool())
    .await
    .expect("count backfilled");
    assert_eq!(with_path, 32, "depth guard must stop at 32 levels");

    cleanup(&store, &organisation).await;
}
