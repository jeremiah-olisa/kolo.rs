//! HTTP authentication and tenancy boundary tests.
//!
//! `T-E2E-AUTH` proves the bearer door: no token -> 401, a valid token missing
//! the required permission -> 403 with a stable code, and the permission ->
//! 200. `T-E2E-004` proves the signed `org` claim wins over anything in the
//! request body: tenant A cannot read tenant B's balance by naming it.
//!
//! The router is driven directly with `tower::ServiceExt::oneshot`; no socket
//! is opened.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use kolo_core::ports::{NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{LedgerConfig, LedgerId, Principal, REALM_JOURNAL_POST, REALM_REPORT_READ};
use kolo_server::{build_context, router_with_auth, AuthConfig};
use kolo_service::default_ledger;
use kolo_service::v2::PostBuilder;
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

const SECRET: &[u8] = b"kolo-http-auth-test-secret-00000";

struct Tenant {
    tenant: String,
    book: String,
    cash: String,
    payable: String,
}

#[tokio::test]
async fn t_e2e_auth_requires_a_token_and_a_permission() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let app = build_app(store.clone());
    let tenant = seed_tenant(store.pool(), "auth").await;

    let balance_body =
        json!({"accountId": tenant.cash, "bookId": tenant.book, "mode": "authoritative"});

    let response = app
        .clone()
        .oneshot(json_request(
            "/ops/accounts.get_balance",
            balance_body.clone(),
            None,
        ))
        .await
        .expect("anonymous response");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let body = body_json(response).await;
    assert_eq!(body["code"], "unauthorized");
    eprintln!("T-E2E-AUTH no-token -> 401 {:?}", body["code"]);

    // C# S17-B02: journal.post implies reads, so it is NOT unprivileged.
    let unprivileged = token(&tenant.tenant, &["finance.unrelated"]);
    let response = app
        .clone()
        .oneshot(json_request(
            "/ops/accounts.get_balance",
            balance_body.clone(),
            Some(&unprivileged),
        ))
        .await
        .expect("unprivileged response");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = body_json(response).await;
    assert_eq!(body["code"], "permission_denied", "stable 403 code: {body}");
    eprintln!("T-E2E-AUTH missing-permission -> 403 {:?}", body["code"]);

    let privileged = token(&tenant.tenant, &[REALM_REPORT_READ]);
    let response = app
        .oneshot(json_request(
            "/ops/accounts.get_balance",
            balance_body,
            Some(&privileged),
        ))
        .await
        .expect("privileged response");
    assert_eq!(response.status(), StatusCode::OK);
    eprintln!("T-E2E-AUTH permission -> 200");
}

#[tokio::test]
async fn t_e2e_004_token_tenant_wins_over_body_tenant() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let app = build_app(store.clone());
    let tenant_a = seed_tenant(store.pool(), "a").await;
    let tenant_b = seed_tenant(store.pool(), "b").await;

    let token_a = token(&tenant_a.tenant, &[REALM_REPORT_READ, REALM_JOURNAL_POST]);
    post_entry(&app, &token_a, &tenant_a, "TENANT-A-001").await;

    // Naming tenant B's account and organisation in the body must not widen
    // the authenticated tenant A scope.
    let response = app
        .clone()
        .oneshot(json_request(
            "/ops/accounts.get_balance",
            json!({
                "accountId": tenant_b.cash,
                "bookId": tenant_b.book,
                "mode": "authoritative",
                "organisationId": tenant_b.tenant,
                "tenantId": tenant_b.tenant,
            }),
            Some(&token_a),
        ))
        .await
        .expect("cross-tenant balance response");
    assert!(
        response.status() == StatusCode::NOT_FOUND || response.status() == StatusCode::FORBIDDEN,
        "tenant A must not read tenant B, got {}",
        response.status()
    );
    let body = body_json(response).await;
    assert_eq!(body["code"], "not_found", "cross-tenant body: {body}");
    eprintln!("T-E2E-004 cross-tenant balance -> 404 {:?}", body["code"]);

    // A body filter naming tenant B is overwritten by the trusted principal.
    let response = app
        .oneshot(json_request(
            "/ops/reporting.list_journal_entries",
            json!({"filter": {"organisation_id": tenant_b.tenant}}),
            Some(&token_a),
        ))
        .await
        .expect("scoped list response");
    assert_eq!(response.status(), StatusCode::OK);
    let page = body_json(response).await;
    let items = page["items"].as_array().expect("page items");
    assert_eq!(page["total_count"], 1, "only tenant A's entry: {page}");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["reference"], "TENANT-A-001");
    assert_eq!(items[0]["organisation_id"], tenant_a.tenant);
    eprintln!("T-E2E-004 body tenant ignored; page scoped to A");
}

fn build_app(store: PostgresStore) -> Router {
    let key = b"kolo-http-auth-hmac-key-000000";
    let context = build_context(
        LedgerConfig::default(),
        Principal::new(
            LedgerId::parse_dotnet_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").unwrap(),
            None,
        ),
        Arc::new(StaticAuthz::allow([REALM_REPORT_READ, REALM_JOURNAL_POST])),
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
    router_with_auth(ledger, Some(Arc::new(AuthConfig::hs256(SECRET))))
}

async fn post_entry(app: &Router, token: &str, tenant: &Tenant, reference: &str) {
    let mut builder = PostBuilder::new();
    builder
        .reference(reference)
        .description("tenant scoped entry")
        .book(&tenant.book)
        .debit(&tenant.cash, "7.00")
        .credit(&tenant.payable, "7.00");
    let request = builder.commit().expect("builder commit");
    let mut request = request;
    // The fixture's cash account has no opening balance; this test proves the
    // transport reaches record_entry, not the funding rule.
    request["checkBalance"] = json!(false);
    let response = app
        .clone()
        .oneshot(json_request(
            "/ops/journal.record_entry",
            request,
            Some(token),
        ))
        .await
        .expect("record entry response");
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "post as {}",
        tenant.tenant
    );
}

fn token(org: &str, permissions: &[&str]) -> String {
    let exp = SystemTime::now()
        .checked_add(Duration::from_secs(3_600))
        .expect("expiry")
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs() as usize;
    let claims = json!({
        "sub": "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
        "org": org,
        "permissions": permissions,
        "exp": exp,
    });
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(SECRET),
    )
    .expect("mint token")
}

fn json_request(uri: &str, body: Value, token: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder.body(Body::from(body.to_string())).expect("request")
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("json body")
}

async fn seed_tenant(pool: &sqlx::PgPool, tag: &str) -> Tenant {
    let tenant = Uuid::now_v7().to_string();
    let book = Uuid::now_v7().to_string();
    let cash = Uuid::now_v7().to_string();
    let payable = Uuid::now_v7().to_string();
    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','{tag}','{tag}-{book}','NGN','General','{tenant}',true,now());
INSERT INTO finance."Accounts" ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem","AllowNegativeBalance","CreatedAt","UpdatedAt")
VALUES
 ('{cash}','1000-{book}','Cash','Asset','NGN','{tenant}',false,false,now(),now()),
 ('{payable}','2000-{book}','Payable','Liability','NGN','{tenant}',false,false,now(),now());
"#
    );
    sqlx::raw_sql(&sql)
        .execute(pool)
        .await
        .expect("seed tenant");
    Tenant {
        tenant,
        book,
        cash,
        payable,
    }
}
