//! Transport-level v2 -> v1 compatibility test.
//!
//! `T-E2E-001` walks the HTTP door end to end: post through the axum router,
//! read the trial balance, list the journal page and verify the hash chain.
//! `T-E2E-MONEY` proves every money-shaped field crosses the wire as a fixed
//! 8-decimal JSON string, never a JSON number.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use kolo_core::ports::{NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{LedgerConfig, LedgerId, Principal};
use kolo_server::{build_context, router};
use kolo_service::default_ledger;
use kolo_service::v2::PostBuilder;
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

const MONEY_SCALE: i128 = 100_000_000;

#[tokio::test]
async fn post_builder_to_record_entry_to_balance_over_http() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");

    let tenant = Uuid::now_v7().to_string();
    let book = Uuid::now_v7().to_string();
    let cash = Uuid::now_v7().to_string();
    let payable = Uuid::now_v7().to_string();
    seed(store.pool(), &tenant, &book, &cash, &payable).await;

    let key = b"kolo-transport-hmac-key-000000";
    let context = build_context(
        LedgerConfig::default(),
        Principal::new(
            LedgerId::parse_dotnet_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").unwrap(),
            Some(LedgerId::parse_dotnet_str(&tenant).unwrap()),
        ),
        Arc::new(StaticAuthz::allow_all()),
        Arc::new(NoopAuditSink),
        Arc::new(store.clone()),
        Arc::new(StaticHashKeyProvider::new(
            Some("dev-key".to_owned()),
            key.to_vec(),
        )),
    )
    .with_reads(Arc::new(store.clone()))
    .with_journal_store(Arc::new(store.clone()))
    .with_audit_store(Arc::new(store.clone()))
    .with_period_store(Arc::new(store));
    let ledger = Arc::new(default_ledger(context).expect("ledger"));
    let app = router(ledger);

    let mut builder = PostBuilder::new();
    builder
        .reference("HTTP-001")
        .description("v2 over HTTP")
        .book(&book)
        .debit(&cash, "10.00")
        .credit(&payable, "10.00");
    let request = builder.commit().expect("builder commit");
    let mut request = request;
    // The fixture's cash account has no opening balance; this end-to-end test
    // exercises the transport and money rendering, not the funding rule.
    request["checkBalance"] = json!(false);

    let response = app
        .clone()
        .oneshot(json_request("/ops/journal.validate_entry", request.clone()))
        .await
        .expect("validate response");
    assert_eq!(response.status(), StatusCode::OK);
    let validated = body_json(response).await;
    assert_eq!(validated["valid"], true);
    assert_eq!(validated["lines"], 2);

    let response = app
        .clone()
        .oneshot(json_request("/ops/journal.record_entry", request))
        .await
        .expect("record_entry response");
    let status = response.status();
    let entry = body_json(response).await;
    eprintln!("record_entry status={status} body={entry}");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(entry["sequence_number"], 1);
    assert_eq!(entry["previous_hash"], "GENESIS");
    assert_eq!(entry["lines"][0]["balance_before"], "0.00000000");
    assert_eq!(entry["lines"][0]["balance_after"], "10.00000000");
    assert_eq!(entry["hash"].as_str().unwrap().len(), 64);
    assert!(
        entry["id"].is_string(),
        "id must be a GUID string, got {}",
        entry["id"]
    );
    assert!(entry["organisation_id"].is_string());
    assert_money_strings(&entry, "record_entry");

    let response = app
        .clone()
        .oneshot(json_request(
            "/ops/accounts.get_balance",
            json!({"accountId": cash, "bookId": book, "mode": "authoritative"}),
        ))
        .await
        .expect("balance response");
    assert_eq!(response.status(), StatusCode::OK);
    let balance = body_json(response).await;
    assert_eq!(balance["balance"], "10.00000000");
    assert_eq!(balance["mode"], "authoritative");

    // T-E2E-001: the same posted entry is visible through the reporting and
    // audit doors.
    let response = app
        .clone()
        .oneshot(json_request(
            "/ops/reporting.trial_balance",
            json!({"bookId": book}),
        ))
        .await
        .expect("trial balance response");
    assert_eq!(response.status(), StatusCode::OK);
    let trial_balance = body_json(response).await;
    assert_trial_balance(&trial_balance, &cash, &payable);
    assert_money_strings(&trial_balance, "trial_balance");

    let response = app
        .clone()
        .oneshot(json_request(
            "/ops/reporting.list_journal_entries",
            json!({"filter": {}}),
        ))
        .await
        .expect("list response");
    assert_eq!(response.status(), StatusCode::OK);
    let page = body_json(response).await;
    let items = page["items"].as_array().expect("page items");
    assert_eq!(items.len(), 1, "one page item: {page}");
    assert_eq!(page["total_count"], 1);
    assert_eq!(items[0]["reference"], "HTTP-001");
    assert_eq!(items[0]["organisation_id"], tenant);
    assert_money_strings(&page, "list_journal_entries");

    let response = app
        .oneshot(json_request("/ops/audit.verify_integrity", json!({})))
        .await
        .expect("verify response");
    assert_eq!(response.status(), StatusCode::OK);
    let verification = body_json(response).await;
    assert_eq!(verification["entries_checked"], 1);
    assert_eq!(verification["lines_checked"], 2);
    assert!(
        audit_ok(&verification),
        "integrity report must be ok, got {verification}"
    );
    eprintln!("T-E2E-001 ok: post -> trial balance -> list -> verify");
}

/// The audit report has no literal `ok` field on the wire; `AuditReport::ok()`
/// is serialized as an empty `failures` array. Assert that semantic contract.
fn audit_ok(report: &Value) -> bool {
    report["failures"]
        .as_array()
        .is_some_and(|failures| failures.is_empty())
}

fn assert_trial_balance(trial_balance: &Value, cash: &str, payable: &str) {
    let accounts = trial_balance["accounts"]
        .as_array()
        .expect("trial balance accounts");
    let cash_row = row_for(accounts, cash);
    assert_eq!(cash_row["debit"], "10.00000000");
    assert_eq!(cash_row["credit"], "0.00000000");
    assert_eq!(cash_row["balance"], "10.00000000");
    let payable_row = row_for(accounts, payable);
    assert_eq!(payable_row["debit"], "0.00000000");
    assert_eq!(payable_row["credit"], "10.00000000");

    let debit_total: i128 = accounts.iter().map(|row| scaled_money(&row["debit"])).sum();
    let credit_total: i128 = accounts
        .iter()
        .map(|row| scaled_money(&row["credit"]))
        .sum();
    assert_eq!(debit_total, credit_total, "trial balance must balance");
    assert_eq!(debit_total, 10 * MONEY_SCALE);
}

fn row_for<'a>(accounts: &'a [Value], account_id: &str) -> &'a Value {
    accounts
        .iter()
        .find(|row| row["account_id"] == account_id)
        .unwrap_or_else(|| panic!("no trial balance row for {account_id}"))
}

/// Recursively assert every money-shaped key is a fixed 8-decimal string.
/// Boolean flags (`is_debit`, `is_reversal`) contain "debit"/"credit" in their
/// names but are flags, not amounts, so they are excluded explicitly.
fn assert_money_strings(value: &Value, context: &str) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if is_money_key(key) {
                    let text = child.as_str().unwrap_or_else(|| {
                        panic!("{context}: money field {key:?} must be a JSON string, got {child}")
                    });
                    assert!(
                        is_fixed_8(text),
                        "{context}: money field {key:?} must match ^-?[0-9]+\\.[0-9]{{8}}$, got {text:?}"
                    );
                }
                assert_money_strings(child, context);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_money_strings(item, context);
            }
        }
        _ => {}
    }
}

fn is_money_key(key: &str) -> bool {
    if key.starts_with("is_") {
        return false;
    }
    ["amount", "balance", "debit", "credit"]
        .iter()
        .any(|needle| key.contains(needle))
}

fn is_fixed_8(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let Some((whole, fraction)) = body.split_once('.') else {
        return false;
    };
    !whole.is_empty()
        && whole.chars().all(|ch| ch.is_ascii_digit())
        && fraction.len() == 8
        && fraction.chars().all(|ch| ch.is_ascii_digit())
}

fn scaled_money(text: &Value) -> i128 {
    let text = text.as_str().expect("money is a JSON string");
    assert!(is_fixed_8(text), "unexpected money value {text:?}");
    let (sign, body) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text),
    };
    let (whole, fraction) = body.split_once('.').expect("fixed 8 money");
    let whole: i128 = whole.parse().expect("whole units");
    let fraction: i128 = fraction.parse().expect("fraction units");
    sign * (whole * MONEY_SCALE + fraction)
}

fn json_request(uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("request")
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("json body")
}

async fn seed(pool: &sqlx::PgPool, tenant: &str, book: &str, cash: &str, payable: &str) {
    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','HTTP','HTTP-{book}','NGN','General','{tenant}',true,now());
INSERT INTO finance."Accounts" ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem","AllowNegativeBalance","CreatedAt","UpdatedAt")
VALUES
 ('{cash}','1000-{book}','Cash','Asset','NGN','{tenant}',false,false,now(),now()),
 ('{payable}','2000-{book}','Payable','Liability','NGN','{tenant}',false,false,now(),now());
"#
    );
    sqlx::raw_sql(&sql).execute(pool).await.expect("seed");
}
