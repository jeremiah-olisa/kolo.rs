//! Account-level posting-policy acceptance tests (`t_policy_*`).
//!
//! ```bash
//! KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
//!   cargo test -p kolo-app --test account_policies -- --test-threads=1
//! ```

use std::sync::Arc;

use kolo_core::ports::{FixedClock, NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Money, Principal, Timestamp};
use kolo_server::build_context;
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

const TEST_HMAC_KEY: &[u8] = b"kolo-account-policies-hmac-key";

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

fn build_ledger(store: &PostgresStore, tenant: &str, config: LedgerConfig) -> Ledger {
    let mut context = build_context(
        config,
        Principal::new(
            LedgerId::parse_dotnet_str("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb").unwrap(),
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

async fn seed_book(pool: &PgPool, tenant: &str) -> String {
    let book = Uuid::now_v7().to_string();
    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','Main','MAIN-{book}','NGN','General','{tenant}',true,now());
"#
    );
    sqlx::raw_sql(&sql).execute(pool).await.expect("seed_book");
    book
}

#[allow(clippy::too_many_arguments)]
async fn seed_account(
    pool: &PgPool,
    tenant: &str,
    code: &str,
    name: &str,
    account_type: &str,
    is_system: bool,
    allow_negative: bool,
    allow_contra_normal: bool,
    minimum_balance: Option<&str>,
    maximum_balance: Option<&str>,
    minimum_transaction_amount: Option<&str>,
    maximum_transaction_amount: Option<&str>,
    allowed_posting_sides: &str,
) -> String {
    let id = Uuid::now_v7().to_string();
    let numeric = |value: Option<&str>| match value {
        Some(value) => format!("{value}::numeric"),
        None => "NULL".to_owned(),
    };
    let org_sql = if is_system {
        "NULL".to_owned()
    } else {
        format!("'{tenant}'")
    };
    let sql = format!(
        r#"
INSERT INTO finance."Accounts" (
    "Id","Code","Name","Type","Currency","OrganisationId",
    "IsSystem","AllowNegativeBalance","AllowContraNormalPosting","MinimumBalance",
    "MaximumBalance","MinimumTransactionAmount","MaximumTransactionAmount","AllowedPostingSides",
    "CreatedAt","UpdatedAt"
)
VALUES (
    '{id}','{code}','{name}','{account_type}','NGN',{org_sql},
    {is_system},{allow_negative},{allow_contra_normal},{minimum},
    {maximum},{minimum_tx},{maximum_tx},'{allowed_posting_sides}',
    now(),now()
);
"#,
        minimum = numeric(minimum_balance),
        maximum = numeric(maximum_balance),
        minimum_tx = numeric(minimum_transaction_amount),
        maximum_tx = numeric(maximum_transaction_amount),
    );
    sqlx::raw_sql(&sql)
        .execute(pool)
        .await
        .expect("seed_account");
    id
}

async fn journal_entry_count(pool: &PgPool, tenant: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*)::bigint FROM finance."JournalEntries" WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(tenant)
    .fetch_one(pool)
    .await
    .expect("count journal entries")
}

async fn max_sequence_number(pool: &PgPool, tenant: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        r#"SELECT COALESCE(MAX("SequenceNumber"), 0)::bigint FROM finance."JournalEntries" WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(tenant)
    .fetch_one(pool)
    .await
    .expect("max sequence number")
}

async fn account_count(pool: &PgPool, tenant: &str, code: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*)::bigint FROM finance."Accounts" WHERE "OrganisationId" = $1::uuid AND "Code" = $2"#,
    )
    .bind(tenant)
    .bind(code)
    .fetch_one(pool)
    .await
    .expect("count accounts")
}

fn entry(book: &str, reference: &str, lines: Vec<Value>) -> Value {
    json!({
        "bookId": book,
        "reference": reference,
        "description": "policy test entry",
        "lines": lines,
        // These fixtures seed account policies directly and deliberately start
        // accounts at zero (and overdraw them to exercise caps/floors). That is
        // the scenario under test, so only the default-on debit-sufficiency
        // guard is bypassed here; every policy/gap rule still runs.
        "checkBalance": false,
    })
}

fn line(account_id: &str, amount: &str, entry_type: &str, currency: &str) -> Value {
    json!({ "accountId": account_id, "amount": amount, "entryType": entry_type, "currency": currency })
}

async fn fund(ledger: &Ledger, book: &str, cash: &str, payable: &str, amount: &str) {
    ledger
        .call(
            "journal.record_entry",
            entry(
                book,
                &format!("FUND-{amount}"),
                vec![
                    line(cash, amount, "Debit", "NGN"),
                    line(payable, amount, "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("funding entry must succeed");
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

async fn create(ledger: &Ledger, body: Value) -> Result<Value, KoloError> {
    ledger.call("accounts.create_account", body).await
}

fn create_body(code: &str, extra: Value) -> Value {
    let mut body = json!({
        "code": code,
        "name": "Policy Account",
        "account_type": "Asset",
        "currency": "NGN"
    });
    for (key, value) in extra.as_object().expect("extra object") {
        body[key] = value.clone();
    }
    body
}

fn money_is(value: &Value, expected: &str) -> bool {
    let actual = value.as_str().expect("money string");
    let actual = actual.parse::<Money>().expect("actual money");
    let expected = expected.parse::<Money>().expect("expected money");
    actual.format_f8() == expected.format_f8()
}

// ---------------------------------------------------------------------------
// Create
// ---------------------------------------------------------------------------

#[tokio::test]
async fn t_policy_001_create_defaults_preserve_behaviour() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let response = create(&ledger, create_body("1001", json!({})))
        .await
        .expect("create with old payload");
    assert_eq!(response["maximum_balance"], Value::Null);
    assert_eq!(response["minimum_transaction_amount"], Value::Null);
    assert_eq!(response["maximum_transaction_amount"], Value::Null);
    assert_eq!(response["allowed_posting_sides"], "Both");
}

#[tokio::test]
async fn t_policy_002_004_create_round_trips_each_policy_field() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let response = create(
        &ledger,
        create_body(
            "1002",
            json!({
                "maximumBalance": "1000000.00",
                "minimumTransactionAmount": "1.00",
                "maximumTransactionAmount": "50000.00",
                "allowedPostingSides": "DebitOnly"
            }),
        ),
    )
    .await
    .expect("create with policies");

    assert_eq!(response["maximum_balance"], "1000000.00");
    assert_eq!(response["minimum_transaction_amount"], "1.00");
    assert_eq!(response["maximum_transaction_amount"], "50000.00");
    assert_eq!(response["allowed_posting_sides"], "DebitOnly");

    let listed = list_account(&ledger, "1002").await;
    assert!(money_is(&listed["maximum_balance"], "1000000.00"));
    assert!(money_is(&listed["minimum_transaction_amount"], "1.00"));
    assert!(money_is(&listed["maximum_transaction_amount"], "50000.00"));
    assert_eq!(listed["allowed_posting_sides"], "DebitOnly");
}

#[tokio::test]
async fn t_policy_005_create_allowed_sides_each_value() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    for (index, value) in ["Both", "DebitOnly", "CreditOnly"].iter().enumerate() {
        let code = format!("11{index:02}");
        let response = create(
            &ledger,
            create_body(&code, json!({ "allowed_posting_sides": value })),
        )
        .await
        .expect("create each side");
        assert_eq!(response["allowed_posting_sides"], *value);
    }
}

#[tokio::test]
async fn t_policy_006_create_rejects_unknown_side() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    for value in ["Debit", "credit", ""] {
        let result = create(
            &ledger,
            create_body("1200", json!({ "allowed_posting_sides": value })),
        )
        .await;
        assert!(result.is_err(), "side {value:?} must be rejected");
    }
    assert_eq!(account_count(store.pool(), &tenant, "1200").await, 0);
}

#[tokio::test]
async fn t_policy_007_create_rejects_invalid_numeric_policies() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let invalid = [
        json!({ "minimumTransactionAmount": "-1.00" }),
        json!({ "maximumTransactionAmount": "-1.00" }),
        json!({
            "minimumTransactionAmount": "10.00",
            "maximumTransactionAmount": "9.00"
        }),
        json!({
            "minimumBalance": "10.00",
            "maximumBalance": "9.00"
        }),
        json!({ "minimumBalance": "1.123456789" }),
        json!({ "maximumTransactionAmount": "1.123456789" }),
    ];
    for extra in invalid {
        let result = create(&ledger, create_body("1300", extra)).await;
        assert!(matches!(result, Err(KoloError::Validation(_))));
        assert_eq!(account_count(store.pool(), &tenant, "1300").await, 0);
    }
}

#[tokio::test]
async fn t_policy_008_create_accepts_camel_case_aliases() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let response = create(
        &ledger,
        create_body(
            "1400",
            json!({
                "maximumBalance": "-5.00",
                "minimumTransactionAmount": "0.01",
                "maximumTransactionAmount": "20.00",
                "allowedPostingSides": "CreditOnly"
            }),
        ),
    )
    .await
    .expect("camelCase create");
    assert_eq!(response["maximum_balance"], "-5.00");
    assert_eq!(response["minimum_transaction_amount"], "0.01");
    assert_eq!(response["maximum_transaction_amount"], "20.00");
    assert_eq!(response["allowed_posting_sides"], "CreditOnly");
}

// ---------------------------------------------------------------------------
// Update
// ---------------------------------------------------------------------------

#[tokio::test]
async fn t_policy_009_update_each_policy_field() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let created = create(&ledger, create_body("1500", json!({})))
        .await
        .expect("create");
    let id = created["id"].as_str().unwrap().to_owned();

    ledger
        .call(
            "accounts.update_account",
            json!({
                "accountId": id,
                "maximum_balance": "500.00",
                "minimum_transaction_amount": "2.00",
                "maximum_transaction_amount": "250.00",
                "allowed_posting_sides": "CreditOnly"
            }),
        )
        .await
        .expect("update policies");

    let listed = list_account(&ledger, "1500").await;
    assert!(money_is(&listed["maximum_balance"], "500.00"));
    assert!(money_is(&listed["minimum_transaction_amount"], "2.00"));
    assert!(money_is(&listed["maximum_transaction_amount"], "250.00"));
    assert_eq!(listed["allowed_posting_sides"], "CreditOnly");

    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": id, "maximumBalance": "600.00" }),
        )
        .await
        .expect("update only maximum");
    let listed = list_account(&ledger, "1500").await;
    assert!(money_is(&listed["maximum_balance"], "600.00"));
    assert!(money_is(&listed["minimum_transaction_amount"], "2.00"));
    assert_eq!(listed["allowed_posting_sides"], "CreditOnly");
}

#[tokio::test]
async fn t_policy_010_update_clears_each_nullable_policy() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let created = create(
        &ledger,
        create_body(
            "1600",
            json!({
                "maximumBalance": "500.00",
                "minimumTransactionAmount": "2.00",
                "maximumTransactionAmount": "250.00"
            }),
        ),
    )
    .await
    .expect("create");
    let id = created["id"].as_str().unwrap().to_owned();

    ledger
        .call(
            "accounts.update_account",
            json!({
                "accountId": id,
                "clearMaximumBalance": true,
                "clearMinimumTransactionAmount": true,
                "clearMaximumTransactionAmount": true
            }),
        )
        .await
        .expect("clear policies");
    let listed = list_account(&ledger, "1600").await;
    assert_eq!(listed["maximum_balance"], Value::Null);
    assert_eq!(listed["minimum_transaction_amount"], Value::Null);
    assert_eq!(listed["maximum_transaction_amount"], Value::Null);

    let rejected = ledger
        .call(
            "accounts.update_account",
            json!({
                "accountId": id,
                "maximumBalance": "5.00",
                "clearMaximumBalance": true
            }),
        )
        .await;
    assert!(matches!(rejected, Err(KoloError::Validation(_))));
}

#[tokio::test]
async fn t_policy_011_update_max_below_current_balance_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "1700",
        "Cash",
        "Asset",
        false,
        false,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "2700",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    fund(&ledger, &book, &cash, &payable, "100.00").await;

    let rejected = ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "maximumBalance": "90.00" }),
        )
        .await;
    assert!(matches!(rejected, Err(KoloError::Validation(_))));

    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "maximumBalance": "100.00" }),
        )
        .await
        .expect("ceiling equal to current balance is allowed");
    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "maximumBalance": "110.00" }),
        )
        .await
        .expect("ceiling above current balance is allowed");
}

#[tokio::test]
async fn t_policy_012_update_rejects_crossed_bounds() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let created = create(
        &ledger,
        create_body("1800", json!({ "minimumBalance": "10.00" })),
    )
    .await
    .expect("create");
    let id = created["id"].as_str().unwrap().to_owned();

    let crossed_balance = ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": id, "maximumBalance": "9.00" }),
        )
        .await;
    assert!(matches!(crossed_balance, Err(KoloError::Validation(_))));

    let crossed_lines = ledger
        .call(
            "accounts.update_account",
            json!({
                "accountId": id,
                "minimumTransactionAmount": "10.00",
                "maximumTransactionAmount": "9.00"
            }),
        )
        .await;
    assert!(matches!(crossed_lines, Err(KoloError::Validation(_))));

    let listed = list_account(&ledger, "1800").await;
    assert!(money_is(&listed["minimum_balance"], "10.00"));
    assert_eq!(listed["maximum_balance"], Value::Null);
}

#[tokio::test]
async fn t_policy_013_update_narrows_sides_after_postings() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "1900",
        "Cash",
        "Asset",
        false,
        false,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "2900",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    fund(&ledger, &book, &cash, &payable, "10.00").await;

    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": cash, "allowedPostingSides": "CreditOnly" }),
        )
        .await
        .expect("narrow sides after postings");

    let debit = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "NARROW-DEBIT",
                vec![
                    line(&cash, "1.00", "Debit", "NGN"),
                    line(&payable, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(debit, Err(KoloError::Validation(_))));

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "NARROW-CREDIT",
                vec![
                    line(&payable, "1.00", "Debit", "NGN"),
                    line(&cash, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("credit accepted after narrowing");
}

#[tokio::test]
async fn t_policy_014_update_unknown_account_is_not_found() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let error = ledger
        .call(
            "accounts.update_account",
            json!({
                "accountId": Uuid::now_v7().to_string(),
                "maximumBalance": "1.00"
            }),
        )
        .await
        .expect_err("unknown account must be not found");
    assert!(matches!(error, KoloError::NotFound(_)));
}

// ---------------------------------------------------------------------------
// Posting policies
// ---------------------------------------------------------------------------

#[tokio::test]
async fn t_policy_015_017_minimum_balance_semantics_preserved() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "2000",
        "Cash",
        "Asset",
        false,
        false,
        true,
        Some("50.00"),
        None,
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "3000",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    fund(&ledger, &book, &cash, &payable, "100.00").await;

    let below = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "FLOOR-BELOW",
                vec![
                    line(&payable, "51.00", "Debit", "NGN"),
                    line(&cash, "51.00", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(below, Err(KoloError::Validation(_))));

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "FLOOR-EQUAL",
                vec![
                    line(&payable, "50.00", "Debit", "NGN"),
                    line(&cash, "50.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("projected floor equal is allowed"); // AC-AP-15/16

    let inert = seed_account(
        store.pool(),
        &tenant,
        "2001",
        "Inert",
        "Asset",
        false,
        true,
        false,
        Some("50.00"),
        None,
        None,
        None,
        "Both",
    )
    .await;
    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "FLOOR-INERT",
                vec![
                    line(&payable, "40.00", "Debit", "NGN"),
                    line(&inert, "40.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("floor is inert without contra opt-in"); // AC-AP-17
}

#[tokio::test]
async fn t_policy_018_021_maximum_balance_boundaries() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "2100",
        "Capped",
        "Asset",
        false,
        false,
        false,
        None,
        Some("100.00"),
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "3100",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "CAP-99",
                vec![
                    line(&cash, "99.00", "Debit", "NGN"),
                    line(&payable, "99.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("one below ceiling allowed"); // AC-AP-20

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "CAP-100",
                vec![
                    line(&cash, "1.00", "Debit", "NGN"),
                    line(&payable, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("exactly at ceiling allowed"); // AC-AP-18

    let before = journal_entry_count(store.pool(), &tenant).await;
    let above = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "CAP-101",
                vec![
                    line(&cash, "0.00000001", "Debit", "NGN"),
                    line(&payable, "0.00000001", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(above, Err(KoloError::Validation(_)))); // AC-AP-19
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, before);
}

#[tokio::test]
async fn t_policy_022_maximum_balance_multi_line_aggregate() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "2200",
        "Capped",
        "Asset",
        false,
        false,
        false,
        None,
        Some("100.00"),
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "3200",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let before = journal_entry_count(store.pool(), &tenant).await;
    let result = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "CAP-MULTI",
                vec![
                    line(&cash, "60.00", "Debit", "NGN"),
                    line(&cash, "50.00", "Debit", "NGN"),
                    line(&payable, "110.00", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(result, Err(KoloError::Validation(_))));
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, before);
}

#[tokio::test]
async fn t_policy_023_026_transaction_amount_boundaries() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "2300",
        "Banded",
        "Asset",
        false,
        false,
        false,
        None,
        None,
        Some("10.00"),
        Some("50.00"),
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "3300",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "BAND-MIN",
                vec![
                    line(&cash, "10.00", "Debit", "NGN"),
                    line(&payable, "10.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("line exactly at floor allowed"); // AC-AP-23

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "BAND-MAX",
                vec![
                    line(&cash, "50.00", "Debit", "NGN"),
                    line(&payable, "50.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("line exactly at ceiling allowed"); // AC-AP-25

    let before_count = journal_entry_count(store.pool(), &tenant).await;
    let before_sequence = max_sequence_number(store.pool(), &tenant).await;

    let below = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "BAND-BELOW",
                vec![
                    line(&cash, "9.99999999", "Debit", "NGN"),
                    line(&payable, "9.99999999", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(below, Err(KoloError::Validation(_)))); // AC-AP-24

    let above = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "BAND-ABOVE",
                vec![
                    line(&cash, "50.00000001", "Debit", "NGN"),
                    line(&payable, "50.00000001", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(above, Err(KoloError::Validation(_)))); // AC-AP-26
    assert_eq!(
        journal_entry_count(store.pool(), &tenant).await,
        before_count
    );
    assert_eq!(
        max_sequence_number(store.pool(), &tenant).await,
        before_sequence
    );
}

#[tokio::test]
async fn t_policy_027_030_zero_negative_and_per_line_semantics() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "2400",
        "Banded",
        "Asset",
        false,
        false,
        false,
        None,
        None,
        Some("10.00"),
        Some("50.00"),
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "3400",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let before = journal_entry_count(store.pool(), &tenant).await;

    for (reference, amount) in [("ZERO", "0"), ("NEGATIVE", "-1.00")] {
        let result = ledger
            .call(
                "journal.record_entry",
                entry(
                    &book,
                    reference,
                    vec![
                        line(&cash, amount, "Debit", "NGN"),
                        line(&payable, amount, "Credit", "NGN"),
                    ],
                ),
            )
            .await;
        assert!(matches!(result, Err(KoloError::Validation(_))));
    }
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, before);

    let per_line = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "PER-LINE",
                vec![
                    line(&cash, "9.00", "Debit", "NGN"),
                    line(&cash, "9.00", "Debit", "NGN"),
                    line(&payable, "18.00", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(per_line, Err(KoloError::Validation(_)))); // AC-AP-29
}

#[tokio::test]
async fn t_policy_031_033_allowed_posting_sides() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let debit_only = seed_account(
        store.pool(),
        &tenant,
        "2500",
        "DebitOnly",
        "Asset",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "DebitOnly",
    )
    .await;
    let credit_only = seed_account(
        store.pool(),
        &tenant,
        "2600",
        "CreditOnly",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "CreditOnly",
    )
    .await;
    let both = seed_account(
        store.pool(),
        &tenant,
        "2700",
        "Both",
        "Asset",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let rejected = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "SIDE-CREDIT-DEBITONLY",
                vec![
                    line(&credit_only, "1.00", "Debit", "NGN"),
                    line(&debit_only, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(rejected, Err(KoloError::Validation(_))));

    let rejected = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "SIDE-DEBIT-CREDITONLY",
                vec![
                    line(&credit_only, "1.00", "Debit", "NGN"),
                    line(&both, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(rejected, Err(KoloError::Validation(_))));

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "SIDE-OK",
                vec![
                    line(&debit_only, "1.00", "Debit", "NGN"),
                    line(&credit_only, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("DebitOnly debit and CreditOnly credit accepted");

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "SIDE-BOTH",
                vec![
                    line(&both, "1.00", "Debit", "NGN"),
                    line(&credit_only, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("Both accepts a debit"); // AC-AP-33
}

#[tokio::test]
async fn t_policy_034_sides_then_contra_precedence_on_system() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let system = seed_account(
        store.pool(),
        &tenant,
        &format!("SYS-{tenant}"),
        "System",
        "Asset",
        true,
        true,
        false,
        None,
        None,
        None,
        None,
        "CreditOnly",
    )
    .await;
    let liability = seed_account(
        store.pool(),
        &tenant,
        "3500",
        "Liability",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let config = LedgerConfig {
        allow_system_account_posting: true,
        ..LedgerConfig::default()
    };
    let ledger = build_ledger(&store, &tenant, config);

    // A debit is both disallowed by CreditOnly and contra-normal for an Asset.
    // The side policy runs first, then the existing contra-normal rule.
    let error = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "SYS-CONTRA",
                vec![
                    line(&system, "1.00", "Debit", "NGN"),
                    line(&liability, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect_err("debit must be refused");
    assert!(
        error.to_string().contains("does not permit Debit"),
        "side policy must run before contra: {error}"
    );
}

#[tokio::test]
async fn t_policy_036_037_currency_rules() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "2800",
        "Cash",
        "Asset",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "3800",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let mixed = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "CCY-MIXED",
                vec![
                    line(&cash, "1.00", "Debit", "USD"),
                    line(&payable, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(mixed, Err(KoloError::Validation(_))));

    let mismatch = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "CCY-MISMATCH",
                vec![
                    line(&cash, "1.00", "Debit", "USD"),
                    line(&payable, "1.00", "Credit", "USD"),
                ],
            ),
        )
        .await;
    assert!(matches!(mismatch, Err(KoloError::Validation(_))));
}

#[tokio::test]
async fn t_policy_038_039_system_account_precedence() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let system = seed_account(
        store.pool(),
        &tenant,
        &format!("SYS2-{tenant}"),
        "System",
        "Asset",
        true,
        true,
        false,
        None,
        None,
        Some("999.00"),
        None,
        "DebitOnly",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "3900",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;

    let denied = build_ledger(&store, &tenant, LedgerConfig::default());
    let error = denied
        .call(
            "journal.record_entry",
            entry(
                &book,
                "SYS-DENIED",
                vec![
                    line(&system, "0.01", "Debit", "NGN"),
                    line(&payable, "0.01", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect_err("system posting is denied");
    assert!(error.to_string().contains("system account"), "{error}");

    let allowed = build_ledger(
        &store,
        &tenant,
        LedgerConfig {
            allow_system_account_posting: true,
            ..LedgerConfig::default()
        },
    );
    let error = allowed
        .call(
            "journal.record_entry",
            entry(
                &book,
                "SYS-POLICY",
                vec![
                    line(&system, "0.01", "Debit", "NGN"),
                    line(&payable, "0.01", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect_err("line floor applies to a permitted system account");
    assert!(
        error.to_string().contains("minimum transaction amount"),
        "{error}"
    );
}

// ---------------------------------------------------------------------------
// Exemptions and security
// ---------------------------------------------------------------------------

#[tokio::test]
async fn t_policy_040_041_closing_bypasses_new_policies_only() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "4000",
        "Cash",
        "Asset",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let revenue = seed_account(
        store.pool(),
        &tenant,
        "4100",
        "Revenue",
        "Revenue",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let income_summary = seed_account(
        store.pool(),
        &tenant,
        "3000",
        "Income Summary",
        "Equity",
        false,
        true,
        true,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let retained = seed_account(
        store.pool(),
        &tenant,
        "3100",
        "Retained Earnings",
        "Equity",
        false,
        true,
        true,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let _ = (income_summary, retained);
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "CLOSE-SALE",
                vec![
                    line(&cash, "100.00", "Debit", "NGN"),
                    line(&revenue, "100.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("record revenue");

    // Policies configured after the sale can never block month-end close.
    ledger
        .call(
            "accounts.update_account",
            json!({
                "accountId": revenue,
                "maximumBalance": "100.00",
                "minimumTransactionAmount": "0.01",
                "maximumTransactionAmount": "0.01",
                "allowedPostingSides": "CreditOnly"
            }),
        )
        .await
        .expect("tighten revenue policy after the sale");

    let close = ledger
        .call(
            "closing.close_period",
            json!({ "year": 2026, "month": 6, "bookId": book }),
        )
        .await
        .expect("closing bypasses the new policies");
    assert_eq!(close["locked"], true);
    assert!(
        !close["entries"].as_array().unwrap().is_empty(),
        "closing must post entries"
    );
}

#[tokio::test]
async fn t_policy_042_044_reversal_bypasses_new_policies() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "4400",
        "Cash",
        "Asset",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "4500",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let original = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "REV-ORIGINAL",
                vec![
                    line(&payable, "100.00", "Debit", "NGN"),
                    line(&cash, "100.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("original");
    let entry_id = original["id"].as_str().unwrap().to_owned();

    ledger
        .call(
            "accounts.update_account",
            json!({
                "accountId": cash,
                "allowedPostingSides": "CreditOnly",
                "maximumTransactionAmount": "0.01",
                "maximumBalance": "-1.00"
            }),
        )
        .await
        .expect("tighten policies");

    ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": entry_id, "reason": "policy exemption" }),
        )
        .await
        .expect("reversal bypasses sides, line caps and balance caps");
}

#[tokio::test]
async fn t_policy_045_reverse_a_reversal_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "4600",
        "Cash",
        "Asset",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "4700",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let original = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "REV2-ORIGINAL",
                vec![
                    line(&cash, "5.00", "Debit", "NGN"),
                    line(&payable, "5.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("original");
    let reversal = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": original["id"], "reason": "first" }),
        )
        .await
        .expect("first reversal");
    let error = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": reversal["id"], "reason": "second" }),
        )
        .await
        .expect_err("a reversal cannot itself be reversed");
    assert!(matches!(error, KoloError::Validation(_)));
}

#[tokio::test]
async fn t_policy_046_concurrent_cap_race_one_wins() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "4800",
        "Capped",
        "Asset",
        false,
        false,
        false,
        None,
        Some("100.00"),
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "4900",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    fund(&ledger, &book, &cash, &payable, "60.00").await;
    let before = journal_entry_count(store.pool(), &tenant).await;

    let first = ledger.call(
        "journal.record_entry",
        entry(
            &book,
            "RACE-A",
            vec![
                line(&cash, "30.00", "Debit", "NGN"),
                line(&payable, "30.00", "Credit", "NGN"),
            ],
        ),
    );
    let second = ledger.call(
        "journal.record_entry",
        entry(
            &book,
            "RACE-B",
            vec![
                line(&cash, "30.00", "Debit", "NGN"),
                line(&payable, "30.00", "Credit", "NGN"),
            ],
        ),
    );
    let (first, second) = tokio::join!(first, second);
    let successes = usize::from(first.is_ok()) + usize::from(second.is_ok());
    assert_eq!(successes, 1, "exactly one concurrent posting must win");
    assert_eq!(
        journal_entry_count(store.pool(), &tenant).await,
        before + 1,
        "no partial writes from the losing posting"
    );
}

#[tokio::test]
async fn t_policy_048_050_metadata_rules() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let metadata = json!({ "segment": "retail", "nested": { "a": 1 } });
    let response = create(
        &ledger,
        create_body("5000", json!({ "metadataJson": metadata.to_string() })),
    )
    .await
    .expect("create with metadata");
    let echoed: Value =
        serde_json::from_str(response["metadata_json"].as_str().unwrap()).expect("echoed JSON");
    assert_eq!(echoed, metadata);

    let listed = list_account(&ledger, "5000").await;
    let canonical: Value =
        serde_json::from_str(listed["metadata_json"].as_str().unwrap()).expect("canonical JSON");
    assert_eq!(canonical, metadata);

    let id = response["id"].as_str().unwrap().to_owned();
    let invalid = ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": id, "metadataJson": "{not json" }),
        )
        .await;
    assert!(matches!(invalid, Err(KoloError::Validation(_))));

    for bad in [
        "[]".to_owned(),
        format!("{{\"{}\":1}}", "k".repeat(129)),
        "{\"\":1}".to_owned(),
        format!("{{\"big\":\"{}\"}}", "x".repeat(66_000)),
    ] {
        let result = create(&ledger, create_body("5001", json!({ "metadataJson": bad }))).await;
        assert!(matches!(result, Err(KoloError::Validation(_))), "{bad:.20}");
        assert_eq!(account_count(store.pool(), &tenant, "5001").await, 0);
    }
}

#[tokio::test]
async fn t_policy_049_metadata_filter_uses_containment() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    create(
        &ledger,
        create_body(
            "5010",
            json!({ "metadataJson": "{\"segment\":\"retail\",\"tier\":1}" }),
        ),
    )
    .await
    .expect("create retail");
    create(
        &ledger,
        create_body(
            "5011",
            json!({ "metadataJson": "{\"segment\":\"wholesale\"}" }),
        ),
    )
    .await
    .expect("create wholesale");

    let response = ledger
        .call(
            "accounts.list_accounts",
            json!({ "metadataFilter": "{\"segment\":\"retail\"}" }),
        )
        .await
        .expect("filtered list");
    let codes: Vec<&str> = response["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, vec!["5010"]);
}

#[tokio::test]
async fn t_policy_060_061_policy_rejection_writes_nothing() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "5100",
        "Capped",
        "Asset",
        false,
        false,
        false,
        None,
        Some("0.00"),
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "5200",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let before_entries = journal_entry_count(store.pool(), &tenant).await;
    let before_sequence = max_sequence_number(store.pool(), &tenant).await;

    let error = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "REJECT-NOTHING",
                vec![
                    line(&cash, "1.00", "Debit", "NGN"),
                    line(&payable, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect_err("zero ceiling freezes the account");
    assert!(matches!(error, KoloError::Validation(_)));
    assert!(error.to_string().contains("maximum balance"), "{error}");
    assert_eq!(
        journal_entry_count(store.pool(), &tenant).await,
        before_entries
    );
    assert_eq!(
        max_sequence_number(store.pool(), &tenant).await,
        before_sequence
    );
}

#[tokio::test]
async fn t_policy_063_source_closing_spoof_does_not_bypass() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "5300",
        "DebitOnly",
        "Asset",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "DebitOnly",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "5400",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let mut payload = entry(
        &book,
        "SPOOF-CLOSING",
        vec![
            line(&payable, "1.00", "Debit", "NGN"),
            line(&cash, "1.00", "Credit", "NGN"),
        ],
    );
    payload["source"] = json!("closing");
    let error = ledger
        .call("journal.record_entry", payload)
        .await
        .expect_err("spoofed source must not bypass policy");
    assert!(
        error.to_string().contains("does not permit Credit"),
        "{error}"
    );
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 0);
}

#[tokio::test]
async fn t_policy_064_negative_maximum_balance_semantics() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "5500",
        "Contra",
        "Asset",
        false,
        true,
        false,
        None,
        Some("-5.00"),
        None,
        None,
        "Both",
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "5600",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
        None,
        None,
        None,
        "Both",
    )
    .await;
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let above = ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "NEGCAP-ABOVE",
                vec![
                    line(&payable, "3.00", "Debit", "NGN"),
                    line(&cash, "3.00", "Credit", "NGN"),
                ],
            ),
        )
        .await;
    assert!(matches!(above, Err(KoloError::Validation(_))), "-3 > -5");

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "NEGCAP-EQUAL",
                vec![
                    line(&payable, "5.00", "Debit", "NGN"),
                    line(&cash, "5.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("-5 == ceiling allowed");

    ledger
        .call(
            "journal.record_entry",
            entry(
                &book,
                "NEGCAP-BELOW",
                vec![
                    line(&payable, "1.00", "Debit", "NGN"),
                    line(&cash, "1.00", "Credit", "NGN"),
                ],
            ),
        )
        .await
        .expect("-6 is below the ceiling");
}
