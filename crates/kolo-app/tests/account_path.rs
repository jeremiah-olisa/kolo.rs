//! Service-level account-path acceptance tests (ACW3.7).
//!
//! ```bash
//! KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
//!   cargo test -p kolo-app --test account_path -- --test-threads=1
//! ```

use std::sync::Arc;

use kolo_core::ports::{FixedClock, NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Principal, Timestamp};
use kolo_server::build_context;
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use uuid::Uuid;

const TEST_HMAC_KEY: &[u8] = b"kolo-account-path-hmac-key--00";

async fn connect_store() -> Option<PostgresStore> {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return None;
    };
    Some(
        PostgresStore::connect(&url, "finance")
            .await
            .expect("connect to KOLO_TEST_DATABASE_URL"),
    )
}

fn build_ledger(store: &PostgresStore, tenant: &str) -> Ledger {
    let mut context = build_context(
        LedgerConfig::default(),
        Principal::new(
            LedgerId::parse_dotnet_str("cccccccc-cccc-cccc-cccc-cccccccccccc").unwrap(),
            Some(LedgerId::parse_dotnet_str(tenant).unwrap()),
        ),
        Arc::new(StaticAuthz::allow_all()),
        Arc::new(NoopAuditSink),
        Arc::new(store.clone()),
        Arc::new(StaticHashKeyProvider::new(
            Some("dev-key".to_owned()),
            TEST_HMAC_KEY.to_vec(),
        )),
    )
    .with_reads(Arc::new(store.clone()))
    .with_journal_store(Arc::new(store.clone()))
    .with_audit_store(Arc::new(store.clone()))
    .with_period_store(Arc::new(store.clone()));
    context.clock = Arc::new(FixedClock(
        Timestamp::parse_dotnet_o("2026-06-01T12:00:00.0000000Z").unwrap(),
    ));
    default_ledger(context).expect("default_ledger")
}

fn create_body(code: &str, parent: Option<&str>, extra: Value) -> Value {
    let mut body = json!({
        "code": code,
        "name": format!("Account {code}"),
        "account_type": "Asset",
        "currency": "NGN",
    });
    if let Some(parent) = parent {
        body["parent_account_id"] = json!(parent);
    }
    for (key, value) in extra.as_object().expect("extra object") {
        body[key] = value.clone();
    }
    body
}

async fn create(ledger: &Ledger, body: Value) -> Value {
    ledger
        .call("accounts.create_account", body)
        .await
        .expect("create account")
}

async fn list_account(ledger: &Ledger, code: &str) -> Value {
    let response = ledger
        .call("accounts.list_accounts", json!({}))
        .await
        .expect("list_accounts");
    response["accounts"]
        .as_array()
        .expect("accounts array")
        .iter()
        .find(|row| row["code"] == code)
        .cloned()
        .unwrap_or_else(|| panic!("account {code} not listed"))
}

async fn path_of(ledger: &Ledger, code: &str) -> Value {
    list_account(ledger, code).await["path"].clone()
}

#[tokio::test]
async fn create_derives_path_and_ignores_caller_supplied_path() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant);

    let root = create(
        &ledger,
        create_body(
            "1000",
            None,
            json!({ "path": "/forged/", "Path": "/forged/" }),
        ),
    )
    .await;
    assert_eq!(root["path"], "/1000/");

    let root_id = root["id"].as_str().expect("root id").to_owned();
    let child = create(&ledger, create_body("1100", Some(&root_id), json!({}))).await;
    assert_eq!(child["path"], "/1000/1100/");

    let child_id = child["id"].as_str().expect("child id").to_owned();
    let grandchild = create(&ledger, create_body("1110", Some(&child_id), json!({}))).await;
    assert_eq!(grandchild["path"], "/1000/1100/1110/");
    assert_eq!(path_of(&ledger, "1110").await, "/1000/1100/1110/");
}

#[tokio::test]
async fn update_account_recomputes_paths_for_code_and_reparent() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant);

    let root = create(&ledger, create_body("2000", None, json!({}))).await;
    let root_id = root["id"].as_str().expect("root id").to_owned();
    let child = create(&ledger, create_body("2100", Some(&root_id), json!({}))).await;
    let child_id = child["id"].as_str().expect("child id").to_owned();
    let leaf = create(&ledger, create_body("2110", Some(&child_id), json!({}))).await;
    let leaf_id = leaf["id"].as_str().expect("leaf id").to_owned();
    let other = create(&ledger, create_body("3000", None, json!({}))).await;
    let other_id = other["id"].as_str().expect("other id").to_owned();
    let _ = leaf_id;

    // Code change recomputes the subtree, and a forged `path` is ignored.
    ledger
        .call(
            "accounts.update_account",
            json!({
                "account_id": child_id,
                "code": "2500",
                "path": "/forged/",
            }),
        )
        .await
        .expect("change code");
    assert_eq!(path_of(&ledger, "2500").await, "/2000/2500/");
    assert_eq!(path_of(&ledger, "2110").await, "/2000/2500/2110/");

    // Reparent the renamed branch under another root.
    ledger
        .call(
            "accounts.update_account",
            json!({ "account_id": child_id, "parent_account_id": other_id }),
        )
        .await
        .expect("reparent");
    assert_eq!(path_of(&ledger, "2500").await, "/3000/2500/");
    assert_eq!(path_of(&ledger, "2110").await, "/3000/2500/2110/");
}

#[tokio::test]
async fn cycle_through_service_is_validation_failed_and_writes_nothing() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant);

    let root = create(&ledger, create_body("4000", None, json!({}))).await;
    let root_id = root["id"].as_str().expect("root id").to_owned();
    let child = create(&ledger, create_body("4100", Some(&root_id), json!({}))).await;
    let child_id = child["id"].as_str().expect("child id").to_owned();

    let self_cycle = ledger
        .call(
            "accounts.update_account",
            json!({ "account_id": root_id, "parent_account_id": root_id }),
        )
        .await
        .expect_err("self-parent must be rejected");
    assert!(matches!(self_cycle, KoloError::Validation(_)));

    let descendant_cycle = ledger
        .call(
            "accounts.update_account",
            json!({ "account_id": root_id, "parent_account_id": child_id }),
        )
        .await
        .expect_err("descendant parent must be rejected");
    assert!(matches!(descendant_cycle, KoloError::Validation(_)));

    assert_eq!(path_of(&ledger, "4000").await, "/4000/");
    assert_eq!(path_of(&ledger, "4100").await, "/4000/4100/");
}
