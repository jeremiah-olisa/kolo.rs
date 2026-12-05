//! Postgres-backed parity tests for the remaining non-mandatory C# behaviours:
//! closing currency (S02), account mutation and tenancy (S04/S07b), shared
//! accounts (S08), validation (S11/S23), try-record reference lookup (S12),
//! book balance (S18), DTO attribution (S21), detailed errors (S24) and the
//! reversal approval exemption (S25).

use std::sync::Arc;

use kolo_core::ports::{FixedClock, NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Principal, Timestamp};
use kolo_server::build_context;
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

const TEST_HMAC_KEY: &[u8] = b"kolo-parity-remaining-hmac-key-0";
const DEFAULT_NOW: &str = "2026-12-31T23:59:59.0000000Z";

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

fn build_ledger_at(store: &PostgresStore, tenant: Option<&str>, now_iso: &str) -> Ledger {
    build_ledger_with(store, tenant, LedgerConfig::default(), now_iso)
}

fn build_ledger_with(
    store: &PostgresStore,
    tenant: Option<&str>,
    config: LedgerConfig,
    now_iso: &str,
) -> Ledger {
    let organisation = tenant.map(|id| LedgerId::parse_dotnet_str(id).unwrap());
    let mut context = build_context(
        config,
        Principal::new(
            LedgerId::parse_dotnet_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").unwrap(),
            organisation,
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
    context.clock = Arc::new(FixedClock(Timestamp::parse_dotnet_o(now_iso).unwrap()));
    default_ledger(context).expect("default_ledger")
}

async fn seed_book(pool: &PgPool, tenant: &str, currency: &str) -> String {
    let book = Uuid::now_v7().to_string();
    sqlx::raw_sql(&format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','Main','BOOK-{book}','{currency}','General','{tenant}',true,now());
"#
    ))
    .execute(pool)
    .await
    .expect("seed book");
    book
}

#[allow(clippy::too_many_arguments)]
async fn seed_account(
    pool: &PgPool,
    tenant: Option<&str>,
    code: &str,
    name: &str,
    account_type: &str,
    currency: &str,
    is_system: bool,
    allow_negative: bool,
    allow_contra_normal: bool,
) -> String {
    let id = Uuid::now_v7().to_string();
    let org_sql = tenant
        .map(|value| format!("'{value}'"))
        .unwrap_or_else(|| "NULL".to_owned());
    sqlx::raw_sql(&format!(
        r#"
INSERT INTO finance."Accounts" (
    "Id","Code","Name","Type","Currency","OrganisationId",
    "IsSystem","AllowNegativeBalance","AllowContraNormalPosting",
    "CreatedAt","UpdatedAt")
VALUES ('{id}','{code}','{name}','{account_type}','{currency}',{org_sql},
        {is_system},{allow_negative},{allow_contra_normal},now(),now());
"#
    ))
    .execute(pool)
    .await
    .expect("seed account");
    id
}

/// Two-line balanced entry. `checkBalance` is off because these fixtures are
/// about another rule and deliberately overdraw some accounts.
fn entry_payload(book: &str, reference: &str, lines: &[(&str, &str, &str, &str)]) -> Value {
    let json_lines: Vec<Value> = lines
        .iter()
        .map(|(account_id, amount, entry_type, currency)| {
            json!({
                "accountId": account_id,
                "amount": amount,
                "entryType": entry_type,
                "currency": currency
            })
        })
        .collect();
    json!({
        "bookId": book,
        "reference": reference,
        "description": format!("Scenario {reference}"),
        "checkBalance": false,
        "lines": json_lines,
    })
}

fn transfer(book: &str, reference: &str, debit: &str, credit: &str, amount: &str) -> Value {
    entry_payload(
        book,
        reference,
        &[
            (debit, amount, "Debit", "NGN"),
            (credit, amount, "Credit", "NGN"),
        ],
    )
}

async fn record(ledger: &Ledger, payload: Value) -> Value {
    ledger
        .call("journal.record_entry", payload)
        .await
        .expect("record entry")
}

async fn entry_count(pool: &PgPool, tenant: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*)::bigint FROM finance."JournalEntries"
           WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(tenant)
    .fetch_one(pool)
    .await
    .expect("count entries")
}

fn money_text(value: &Value) -> String {
    value
        .as_str()
        .expect("money must serialize as a string")
        .to_owned()
}

async fn global_max_sequence(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        r#"SELECT COALESCE(MAX("SequenceNumber"), 0)::bigint FROM finance."JournalEntries""#,
    )
    .fetch_one(pool)
    .await
    .expect("global max sequence")
}

// --------------------------------------------------------- S02: closing currency

/// Seed the chart a period close needs: Income Summary, Retained Earnings,
/// Revenue and a balancing Cash account. Like the C# fixture the accounts are
/// NGN; only the book carries the (possibly unparseable) closing currency.
async fn seed_closing_chart(
    pool: &PgPool,
    tenant: &str,
    book_currency: &str,
) -> (String, String, String) {
    let book = seed_book(pool, tenant, book_currency).await;
    for (code, name, account_type) in [
        ("3000", "Income Summary", "Equity"),
        ("3100", "Retained Earnings", "Equity"),
        ("4000", "Revenue", "Revenue"),
    ] {
        seed_account(
            pool,
            Some(tenant),
            code,
            name,
            account_type,
            "NGN",
            false,
            true,
            false,
        )
        .await;
    }
    let revenue = sqlx::query_scalar::<_, String>(
        r#"SELECT "Id"::text FROM finance."Accounts"
           WHERE "OrganisationId" = $1::uuid AND "Code" = '4000'"#,
    )
    .bind(tenant)
    .fetch_one(pool)
    .await
    .expect("revenue id");
    let cash = seed_account(
        pool,
        Some(tenant),
        "1000",
        "Cash",
        "Asset",
        "NGN",
        false,
        true,
        false,
    )
    .await;
    (book, revenue, cash)
}

#[tokio::test]
async fn t_s02_b07_closing_uses_book_currency_with_ngn_fallback() {
    let Some(store) = connect_store().await else {
        return;
    };
    let usd_tenant = Uuid::now_v7().to_string();
    let (usd_book, usd_revenue, usd_cash) =
        seed_closing_chart(store.pool(), &usd_tenant, "USD").await;
    let ledger = build_ledger_at(&store, Some(&usd_tenant), "2026-10-05T12:00:00.0000000Z");
    let mut usd_entry = transfer(&usd_book, "USD-REV", &usd_cash, &usd_revenue, "100.00");
    usd_entry["entryDate"] = json!("2026-09-10T12:00:00.0000000Z");
    record(&ledger, usd_entry).await;
    let closed = ledger
        .call(
            "closing.close_period",
            json!({ "year": 2026, "month": 9, "bookId": usd_book }),
        )
        .await
        .expect("close usd period");
    let currencies = closing_currencies(&closed);
    assert!(!currencies.is_empty(), "{closed}");
    assert!(
        currencies.iter().all(|currency| currency == "USD"),
        "closing must use the book currency: {currencies:?}"
    );

    let xyz_tenant = Uuid::now_v7().to_string();
    let (xyz_book, xyz_revenue, xyz_cash) =
        seed_closing_chart(store.pool(), &xyz_tenant, "XYZ").await;
    let xyz_ledger = build_ledger_at(&store, Some(&xyz_tenant), "2026-10-05T12:00:00.0000000Z");
    let mut xyz_entry = transfer(&xyz_book, "XYZ-REV", &xyz_cash, &xyz_revenue, "100.00");
    xyz_entry["entryDate"] = json!("2026-09-10T12:00:00.0000000Z");
    record(&xyz_ledger, xyz_entry).await;
    let closed = xyz_ledger
        .call(
            "closing.close_period",
            json!({ "year": 2026, "month": 9, "bookId": xyz_book }),
        )
        .await
        .expect("close xyz period");
    let currencies = closing_currencies(&closed);
    assert!(!currencies.is_empty(), "{closed}");
    assert!(
        currencies.iter().all(|currency| currency == "NGN"),
        "an unparseable book currency falls back to NGN: {currencies:?}"
    );
}

fn closing_currencies(closed: &Value) -> Vec<String> {
    closed["entries"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .flat_map(|entry| entry["lines"].as_array().cloned().unwrap_or_default())
                .filter_map(|line| line["currency"].as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

// ------------------------------------------------ S04: account mutation

#[tokio::test]
async fn t_s04_b04_cross_tenant_account_update_returns_not_found() {
    let Some(store) = connect_store().await else {
        return;
    };
    let suffix = Uuid::now_v7().simple().to_string();
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    let account = seed_account(
        store.pool(),
        Some(&tenant_a),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let ledger_b = build_ledger_at(&store, Some(&tenant_b), DEFAULT_NOW);

    let error = ledger_b
        .call(
            "accounts.update_account",
            json!({ "accountId": account, "name": "Hijacked" }),
        )
        .await
        .expect_err("a cross-tenant id is a 404");
    assert!(matches!(error, KoloError::NotFound(_)), "{error:?}");

    let name: String =
        sqlx::query_scalar(r#"SELECT "Name" FROM finance."Accounts" WHERE "Id" = $1::uuid"#)
            .bind(&account)
            .fetch_one(store.pool())
            .await
            .expect("read name");
    assert_eq!(name, "Cash");
}

#[tokio::test]
async fn t_s04_b05_allow_negative_balance_frozen_after_first_posting() {
    let Some(store) = connect_store().await else {
        return;
    };
    let suffix = Uuid::now_v7().simple().to_string();
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let equity = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("3000-{suffix}"),
        "Equity",
        "Equity",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);

    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "allowNegativeBalance": true }),
        )
        .await
        .expect("flipping before the first posting is allowed");
    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "allowNegativeBalance": false }),
        )
        .await
        .expect("flipping back before the first posting is allowed");

    record(&ledger, transfer(&book, "S04-B05", &cash, &equity, "10.00")).await;

    let error = ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "allowNegativeBalance": true }),
        )
        .await
        .expect_err("a posted-to account's balance policy is frozen");
    match &error {
        KoloError::Validation(message) => {
            assert!(message.contains("has journal postings"), "{message}");
            assert!(message.contains("AllowNegativeBalance"), "{message}");
        }
        other => panic!("expected a validation failure, got {other:?}"),
    }

    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "name": "Cash at Bank" }),
        )
        .await
        .expect("other fields stay mutable");
    let stored: (String, bool) = sqlx::query_as(
        r#"SELECT "Name", "AllowNegativeBalance" FROM finance."Accounts" WHERE "Id" = $1::uuid"#,
    )
    .bind(&cash)
    .fetch_one(store.pool())
    .await
    .expect("read account");
    assert_eq!(stored, ("Cash at Bank".to_owned(), false));
}

// --------------------------------------------- S07b: read tenancy

#[tokio::test]
async fn t_s07b_b04_accounts_books_and_reconcile_are_tenant_scoped() {
    let Some(store) = connect_store().await else {
        return;
    };
    let suffix = Uuid::now_v7().simple().to_string();
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    let book_a = seed_book(store.pool(), &tenant_a, "NGN").await;
    let book_b = seed_book(store.pool(), &tenant_b, "NGN").await;
    let cash_a = seed_account(
        store.pool(),
        Some(&tenant_a),
        &format!("1000-A-{suffix}"),
        "Cash A",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let revenue_a = seed_account(
        store.pool(),
        Some(&tenant_a),
        &format!("4000-A-{suffix}"),
        "Revenue A",
        "Revenue",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let cash_b = seed_account(
        store.pool(),
        Some(&tenant_b),
        &format!("1000-B-{suffix}"),
        "Cash B",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let revenue_b = seed_account(
        store.pool(),
        Some(&tenant_b),
        &format!("4000-B-{suffix}"),
        "Revenue B",
        "Revenue",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let _system = seed_account(
        store.pool(),
        None,
        &format!("9999-{suffix}"),
        "Shared header",
        "Asset",
        "NGN",
        true,
        false,
        false,
    )
    .await;

    let ledger_a = build_ledger_at(&store, Some(&tenant_a), DEFAULT_NOW);
    let ledger_b = build_ledger_at(&store, Some(&tenant_b), DEFAULT_NOW);
    record(
        &ledger_a,
        transfer(&book_a, "A-1", &cash_a, &revenue_a, "100.00"),
    )
    .await;
    record(
        &ledger_b,
        transfer(&book_b, "B-1", &cash_b, &revenue_b, "100.00"),
    )
    .await;

    let accounts = ledger_a
        .call("accounts.list_accounts", json!({}))
        .await
        .expect("list accounts");
    let codes: Vec<&str> = accounts["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|account| account["code"].as_str())
        .collect();
    assert!(
        codes.contains(&format!("1000-A-{suffix}").as_str()),
        "{codes:?}"
    );
    assert!(
        codes.contains(&format!("4000-A-{suffix}").as_str()),
        "{codes:?}"
    );
    assert!(
        codes.contains(&format!("9999-{suffix}").as_str()),
        "{codes:?}"
    );
    assert!(
        !codes.contains(&format!("1000-B-{suffix}").as_str()),
        "{codes:?}"
    );

    let books = ledger_a
        .call("books.list", json!({}))
        .await
        .expect("list books");
    let book_ids: Vec<&str> = books["books"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|book| book["id"].as_str())
        .collect();
    assert_eq!(book_ids, vec![book_a.as_str()]);

    let report = ledger_a
        .call(
            "books.reconcile",
            json!({ "sourceBookId": book_a, "targetBookId": book_b }),
        )
        .await
        .expect("reconcile books");
    let difference_accounts: Vec<&str> = report["differences"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|difference| difference["account_id"].as_str())
        .collect();
    assert!(difference_accounts.contains(&cash_a.as_str()), "{report}");
    assert!(
        difference_accounts.contains(&revenue_a.as_str()),
        "{report}"
    );
    assert!(!difference_accounts.contains(&cash_b.as_str()), "{report}");
    assert!(
        !difference_accounts.contains(&revenue_b.as_str()),
        "{report}"
    );
}

#[tokio::test]
async fn t_s07b_b05_create_book_stamps_principal_organisation() {
    let Some(store) = connect_store().await else {
        return;
    };
    let suffix = Uuid::now_v7().simple().to_string();
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    let ledger_a = build_ledger_at(&store, Some(&tenant_a), DEFAULT_NOW);
    let code = format!("SNEAKY-{suffix}");

    let created = ledger_a
        .call(
            "books.create",
            json!({
                "code": code,
                "name": "Own book",
                "currency": "NGN",
                "organisationId": tenant_b,
            }),
        )
        .await
        .expect("create book");
    assert_eq!(created["book"]["organisation_id"], tenant_a.as_str());

    let ledger_b = build_ledger_at(&store, Some(&tenant_b), DEFAULT_NOW);
    let books = ledger_b
        .call("books.list", json!({}))
        .await
        .expect("list tenant B books");
    let codes: Vec<&str> = books["books"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|book| book["code"].as_str())
        .collect();
    assert!(!codes.contains(&code.as_str()), "{codes:?}");
}

// ------------------------------------------------ S08: shared accounts

#[tokio::test]
async fn t_s08_b01_shared_account_is_per_tenant() {
    let Some(store) = connect_store().await else {
        return;
    };
    let suffix = Uuid::now_v7().simple().to_string();
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    let book_a = seed_book(store.pool(), &tenant_a, "NGN").await;
    let book_b = seed_book(store.pool(), &tenant_b, "NGN").await;
    let shared = seed_account(
        store.pool(),
        None,
        &format!("1000-SHARED-{suffix}"),
        "Shared cash",
        "Asset",
        "NGN",
        true,
        false,
        false,
    )
    .await;
    let revenue_a = seed_account(
        store.pool(),
        Some(&tenant_a),
        &format!("4000-A-{suffix}"),
        "Revenue A",
        "Revenue",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let revenue_b = seed_account(
        store.pool(),
        Some(&tenant_b),
        &format!("4000-B-{suffix}"),
        "Revenue B",
        "Revenue",
        "NGN",
        false,
        false,
        false,
    )
    .await;

    let config = LedgerConfig {
        allow_system_account_posting: true,
        ..LedgerConfig::default()
    };
    let ledger_a = build_ledger_with(&store, Some(&tenant_a), config.clone(), DEFAULT_NOW);
    let ledger_b = build_ledger_with(&store, Some(&tenant_b), config, DEFAULT_NOW);
    record(
        &ledger_a,
        transfer(&book_a, "A-500", &shared, &revenue_a, "500.00"),
    )
    .await;
    record(
        &ledger_b,
        transfer(&book_b, "B-500", &shared, &revenue_b, "500.00"),
    )
    .await;

    assert_shared_tenant_view(&ledger_a, &shared, "500.00000000", "A-500").await;
    assert_shared_tenant_view(&ledger_b, &shared, "500.00000000", "B-500").await;
}

async fn assert_shared_tenant_view(ledger: &Ledger, shared: &str, expected: &str, reference: &str) {
    let balance = ledger
        .call(
            "accounts.get_balance",
            json!({ "accountId": shared, "mode": "authoritative" }),
        )
        .await
        .expect("shared account balance");
    assert_eq!(money_text(&balance["balance"]), expected);

    let trial = ledger
        .call("reporting.trial_balance", json!({}))
        .await
        .expect("trial balance");
    let shared_row = trial["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["account_id"] == shared)
        .expect("shared account row");
    assert_eq!(money_text(&shared_row["debit"]), expected);
    assert_eq!(money_text(&shared_row["balance"]), expected);

    let ledger_report = ledger
        .call("reporting.general_ledger", json!({ "accountId": shared }))
        .await
        .expect("general ledger");
    let lines = ledger_report["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1, "{ledger_report}");
    assert_eq!(lines[0]["reference"], reference);
}

// ---------------------------------------------- S11: request validation

#[tokio::test]
async fn t_s11_b05_empty_reference_is_a_validation_error() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);
    let account_a = Uuid::now_v7().to_string();
    let account_b = Uuid::now_v7().to_string();
    let mut payload = transfer(&book, "   ", &account_a, &account_b, "100.00");

    let error = ledger
        .call("journal.record_entry", payload.clone())
        .await
        .expect_err("a blank reference is a request error");
    match &error {
        KoloError::Validation(message) => assert!(message.contains("Reference"), "{message}"),
        other => panic!("expected validation, got {other:?}"),
    }
    assert_eq!(entry_count(store.pool(), &tenant).await, 0);

    payload["reference"] = json!("");
    assert!(ledger.call("journal.record_entry", payload).await.is_err());
    assert_eq!(entry_count(store.pool(), &tenant).await, 0);
}

#[tokio::test]
async fn t_s23_b02_missing_reference_names_reference() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);
    let account_a = Uuid::now_v7().to_string();
    let account_b = Uuid::now_v7().to_string();

    for reference in ["", "   ", "\t\n"] {
        let payload = transfer(&book, reference, &account_a, &account_b, "100.00");
        let error = ledger
            .call("journal.record_entry", payload)
            .await
            .expect_err("a missing reference must be a violation");
        match &error {
            KoloError::Validation(message) => assert!(message.contains("Reference"), "{message}"),
            other => panic!("expected validation, got {other:?}"),
        }
    }
    assert_eq!(entry_count(store.pool(), &tenant).await, 0);
}

#[tokio::test]
async fn t_s23_b03_overlong_description_names_description() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);
    let account_a = Uuid::now_v7().to_string();
    let account_b = Uuid::now_v7().to_string();
    let mut payload = transfer(&book, "S23-B03", &account_a, &account_b, "100.00");
    payload["description"] = json!("x".repeat(1001));

    let error = ledger
        .call("journal.record_entry", payload)
        .await
        .expect_err("1001 characters is over the limit");
    match &error {
        KoloError::Validation(message) => assert!(message.contains("Description"), "{message}"),
        other => panic!("expected validation, got {other:?}"),
    }
    assert_eq!(entry_count(store.pool(), &tenant).await, 0);
}

// ------------------------------------------------ S12: try-record lookup

#[tokio::test]
async fn t_s12_b04_reference_matched_only_on_reversal_is_not_replayed() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{}", Uuid::now_v7().simple()),
        "Cash",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let revenue = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("4000-{}", Uuid::now_v7().simple()),
        "Revenue",
        "Revenue",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);
    let original = record(
        &ledger,
        transfer(&book, "S12-ORIGINAL", &cash, &revenue, "10.00"),
    )
    .await;
    let original_id = original["id"].as_str().expect("original id").to_owned();

    let reference = format!("REV-ONLY-{}", Uuid::now_v7().simple());
    let reversal_id = Uuid::now_v7().to_string();
    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."JournalEntries"
           ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash",
            "SignatureVersion","IsReversal","BookId","ReversedEntryId","ReversalReason",
            "OrganisationId","KeyId","Source","CreatedByUserId","CreatedAt")
           VALUES ('{reversal_id}', now(), '{reference}', 'seeded reversal', {sequence}, 'GENESIS', '{hash}',
                   'HMAC-SHA256-v3', true, '{book}', '{original_id}', 'seeded',
                   '{tenant}', NULL, 'reversal', 'seeder', now());"#,
        sequence = global_max_sequence(store.pool()).await + 1,
        hash = "cd".repeat(32)
    ))
    .execute(store.pool())
    .await
    .expect("seed reversal");

    // The reference genuinely exists, and it is a reversal.
    let lookup = ledger
        .call("journal.entry_reference", json!({ "reference": reference }))
        .await
        .expect("reference lookup");
    assert_eq!(lookup["entry"]["is_reversal"], true);

    // A posting that reuses the reference must not be treated as an idempotent
    // replay of the reversal: `find_entry_by_reference` excludes reversals, so
    // the unique index surfaces a plain reference conflict instead of the
    // "different payload" path, and nothing new is written.
    let error = ledger
        .call(
            "journal.record_entry",
            transfer(&book, &reference, &cash, &revenue, "10.00"),
        )
        .await
        .expect_err("a reversal-only reference is not a replay");
    match &error {
        KoloError::Conflict(message) => {
            assert_eq!(message, "reference conflict", "{message}");
        }
        other => panic!("expected a reference conflict, got {other:?}"),
    }
    let rows: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM finance."JournalEntries"
           WHERE "OrganisationId" = $1::uuid AND "Reference" = $2"#,
    )
    .bind(&tenant)
    .bind(&reference)
    .fetch_one(store.pool())
    .await
    .expect("count reference rows");
    assert_eq!(rows, 1);
}

// ------------------------------------------------ S18: book balance

#[tokio::test]
async fn t_s18_b05_account_balance_agrees_with_book_balance() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let suffix = Uuid::now_v7().simple().to_string();
    let book_a = seed_book(store.pool(), &tenant, "NGN").await;
    let book_b = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let revenue = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("4000-{suffix}"),
        "Revenue",
        "Revenue",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);
    record(
        &ledger,
        transfer(&book_a, "A-GL-100", &cash, &revenue, "100.00"),
    )
    .await;
    record(
        &ledger,
        transfer(&book_b, "A-PC-40", &cash, &revenue, "40.00"),
    )
    .await;

    let book_balance = ledger
        .call(
            "accounts.get_book_balance",
            json!({ "accountId": cash, "bookId": book_a }),
        )
        .await
        .expect("book balance");
    let account_book_balance = ledger
        .call(
            "accounts.get_account_balance",
            json!({ "accountId": cash, "bookId": book_a }),
        )
        .await
        .expect("account balance scoped to a book");
    assert_eq!(money_text(&book_balance["balance"]), "100.00000000");
    assert_eq!(account_book_balance["balance"], book_balance["balance"]);
    assert_eq!(account_book_balance["account_type"], "Asset");

    let aggregate = ledger
        .call("accounts.get_account_balance", json!({ "accountId": cash }))
        .await
        .expect("aggregate account balance");
    assert_eq!(money_text(&aggregate["balance"]), "140.00000000");
}

// ------------------------------------------------ S21: DTO attribution

#[tokio::test]
async fn t_s21_b01_list_and_detail_carry_attribution() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let suffix = Uuid::now_v7().simple().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let revenue = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("4000-{suffix}"),
        "Revenue",
        "Revenue",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);
    let posted = record(
        &ledger,
        transfer(&book, "S21-ATTR", &cash, &revenue, "100.00"),
    )
    .await;
    let entry_id = posted["id"].as_str().expect("entry id").to_owned();

    let detail = ledger
        .call(
            "reporting.journal_entry_detail",
            json!({ "entryId": entry_id }),
        )
        .await
        .expect("detail");
    assert_eq!(detail["organisation_id"], tenant.as_str());
    assert_eq!(detail["key_id"], "dev-key");

    let list = ledger
        .call("reporting.list_journal_entries", json!({ "filter": {} }))
        .await
        .expect("list");
    let item = &list["items"].as_array().unwrap()[0];
    assert_eq!(item["organisation_id"], tenant.as_str());
    assert_eq!(item["key_id"], "dev-key");
}

async fn seed_legacy_entry(
    pool: &PgPool,
    _tenant: &str,
    book: &str,
    debit: &str,
    credit: &str,
    reference: &str,
) -> String {
    let entry_id = Uuid::now_v7().to_string();
    let sequence = global_max_sequence(pool).await + 1;
    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."JournalEntries"
           ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash",
            "SignatureVersion","IsReversal","BookId","OrganisationId","KeyId","Source",
            "CreatedByUserId","CreatedAt")
           VALUES ('{entry_id}', now(), '{reference}', 'legacy entry', {sequence}, 'GENESIS', '{hash}',
                   'HMAC-SHA256-v3', false, '{book}', NULL, NULL, 'system', 'legacy', now());
           INSERT INTO finance."JournalLines"
           ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency",
            "BalanceBefore","BalanceAfter","CreatedByUserId")
           VALUES (gen_random_uuid(), '{entry_id}', '{debit}'::uuid, 100.00, 'Debit', 'NGN',
                   0, 100.00, 'legacy'),
                  (gen_random_uuid(), '{entry_id}', '{credit}'::uuid, 100.00, 'Credit', 'NGN',
                   0, 100.00, 'legacy');"#,
        hash = "ef".repeat(32)
    ))
    .execute(pool)
    .await
    .expect("seed legacy entry");
    entry_id
}

#[tokio::test]
async fn t_s21_b02_legacy_entry_has_null_attribution() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let suffix = Uuid::now_v7().simple().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        true,
        false,
    )
    .await;
    let revenue = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("4000-{suffix}"),
        "Revenue",
        "Revenue",
        "NGN",
        false,
        true,
        false,
    )
    .await;
    let reference = format!("LEGACY-{suffix}");
    let entry_id =
        seed_legacy_entry(store.pool(), &tenant, &book, &cash, &revenue, &reference).await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);

    let detail = ledger
        .call(
            "reporting.journal_entry_detail",
            json!({ "entryId": entry_id }),
        )
        .await
        .expect("legacy detail");
    assert!(detail["organisation_id"].is_null(), "{detail}");
    assert!(detail["key_id"].is_null(), "{detail}");
    assert_eq!(detail["id"], entry_id.as_str());
    assert_eq!(detail["reference"], reference.as_str());
    assert_eq!(detail["lines"].as_array().unwrap().len(), 2);

    let list = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": { "reference_contains": reference } }),
        )
        .await
        .expect("legacy list");
    let item = &list["items"].as_array().unwrap()[0];
    assert!(item["organisation_id"].is_null(), "{item}");
    assert!(item["key_id"].is_null(), "{item}");
}

#[tokio::test]
async fn t_s21_b04_legacy_detail_json_keeps_null_attribution() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let suffix = Uuid::now_v7().simple().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        true,
        false,
    )
    .await;
    let revenue = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("4000-{suffix}"),
        "Revenue",
        "Revenue",
        "NGN",
        false,
        true,
        false,
    )
    .await;
    let reference = format!("LEGACY-JSON-{suffix}");
    let entry_id =
        seed_legacy_entry(store.pool(), &tenant, &book, &cash, &revenue, &reference).await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);

    let detail = ledger
        .call(
            "reporting.journal_entry_detail",
            json!({ "entryId": entry_id }),
        )
        .await
        .expect("legacy detail");
    let serialized = serde_json::to_string(&detail).expect("serialize detail");
    assert!(
        serialized.contains("\"organisation_id\":null"),
        "{serialized}"
    );
    assert!(serialized.contains("\"key_id\":null"), "{serialized}");

    let round_tripped: Value = serde_json::from_str(&serialized).expect("parse detail");
    assert!(round_tripped["organisation_id"].is_null());
    assert!(round_tripped["key_id"].is_null());
    assert_eq!(round_tripped["id"], detail["id"]);
}

#[tokio::test]
async fn t_s21_b05_account_scoped_list_carries_attribution() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let suffix = Uuid::now_v7().simple().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let revenue = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("4000-{suffix}"),
        "Revenue",
        "Revenue",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);
    record(
        &ledger,
        transfer(&book, "S21-SCOPE", &cash, &revenue, "100.00"),
    )
    .await;

    // Rust has no account-scoped line-count/total projection; the list filter
    // is the analogue and it must still carry attribution.
    let list = ledger
        .call(
            "reporting.list_journal_entries",
            json!({ "filter": { "account_ids": [cash] } }),
        )
        .await
        .expect("account-scoped list");
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["organisation_id"], tenant.as_str());
    assert_eq!(items[0]["key_id"], "dev-key");
    assert_eq!(items[0]["lines"].as_array().unwrap().len(), 2);
}

// ------------------------------------------------ S24: detailed errors

#[tokio::test]
async fn t_s24_b01_default_options_keep_detailed_messages() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let suffix = Uuid::now_v7().simple().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let equity = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("3000-{suffix}"),
        "Equity",
        "Equity",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let ledger = build_ledger_at(&store, Some(&tenant), DEFAULT_NOW);
    let missing = Uuid::now_v7().to_string();

    let book_balance = ledger
        .call(
            "accounts.get_book_balance",
            json!({ "accountId": missing, "bookId": book }),
        )
        .await
        .expect_err("missing account");
    match book_balance {
        KoloError::NotFound(message) => {
            assert_eq!(message, format!("Account {missing} not found."))
        }
        other => panic!("expected NotFound, got {other:?}"),
    }

    let first = Uuid::now_v7().to_string();
    let second = Uuid::now_v7().to_string();
    let missing_entry = ledger
        .call(
            "journal.record_entry",
            transfer(&book, "S24-MISSING", &first, &second, "100.00"),
        )
        .await
        .expect_err("missing accounts");
    let mut expected_ids = [first.clone(), second.clone()];
    expected_ids.sort();
    match missing_entry {
        KoloError::NotFound(message) => assert_eq!(
            message,
            format!(
                "Accounts not found: {}. Create them before recording transactions.",
                expected_ids.join(", ")
            )
        ),
        other => panic!("expected NotFound, got {other:?}"),
    }

    record(
        &ledger,
        transfer(&book, "S24-POSTED", &cash, &equity, "10.00"),
    )
    .await;
    let posted_update = ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "allowNegativeBalance": true }),
        )
        .await
        .expect_err("posted account is frozen");
    match posted_update {
        KoloError::Validation(message) => assert_eq!(
            message,
            format!(
                "Account '1000-{suffix}' has journal postings; AllowNegativeBalance cannot be \
                 changed after the first posting."
            )
        ),
        other => panic!("expected Validation, got {other:?}"),
    }

    let general_ledger = ledger
        .call("reporting.general_ledger", json!({ "accountId": missing }))
        .await
        .expect_err("general ledger missing account");
    match general_ledger {
        KoloError::NotFound(message) => {
            assert_eq!(message, format!("Account {missing} not found."))
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
}

// ------------------------------------------------ S25: approval exemption

#[tokio::test]
async fn t_s25_b05_reversal_not_blocked_by_approval_rule() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let suffix = Uuid::now_v7().simple().to_string();
    let book = seed_book(store.pool(), &tenant, "NGN").await;
    let cash = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("1000-{suffix}"),
        "Cash",
        "Asset",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let equity = seed_account(
        store.pool(),
        Some(&tenant),
        &format!("3000-{suffix}"),
        "Equity",
        "Equity",
        "NGN",
        false,
        false,
        false,
    )
    .await;
    let config = LedgerConfig {
        require_distinct_approver: true,
        ..LedgerConfig::default()
    };
    let ledger = build_ledger_with(&store, Some(&tenant), config, DEFAULT_NOW);

    let original = ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": book,
                "reference": "SOD-ORIGINAL",
                "description": "SOD fixture",
                "checkBalance": false,
                "approvedByUserId": "approver-1",
                "lines": [
                    { "accountId": cash, "amount": "100.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": equity, "amount": "100.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        )
        .await
        .expect("record with an approver");
    assert_eq!(original["approved_by_user_id"], "approver-1");

    let reversal = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": original["id"], "reason": "posted in error" }),
        )
        .await
        .expect("a reversal never needs a second approver");
    assert_eq!(reversal["is_reversal"], true);
    assert!(reversal["approved_by_user_id"].is_null(), "{reversal}");
    assert!(reversal["approved_at"].is_null(), "{reversal}");

    let reversals: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM finance."JournalEntries"
           WHERE "OrganisationId" = $1::uuid AND "IsReversal""#,
    )
    .bind(&tenant)
    .fetch_one(store.pool())
    .await
    .expect("count reversals");
    assert_eq!(reversals, 1);
}
