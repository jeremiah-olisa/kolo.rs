//! Transport-level v2 -> v1 compatibility test.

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

    let response = app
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
