//! Postgres-backed integration tests for `kolo_service` operational
//! idempotency (`T-IDEM-010..016`), state transitions (`T-STATE-001..006`),
//! and posting/accounting rules (`T-RULE-001..016`).

use std::sync::Arc;

use kolo_core::ports::{FixedClock, NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Principal, Timestamp};
use kolo_server::build_context;
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

const TEST_HMAC_KEY: &[u8] = b"kolo-idempotency-ops-hmac-key-00";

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
            LedgerId::parse_dotnet_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").unwrap(),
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

struct Seeded {
    tenant: String,
    book: String,
    cash: String,
    payable: String,
}

async fn seed_basic(pool: &PgPool) -> Seeded {
    let tenant = Uuid::now_v7().to_string();
    let book = Uuid::now_v7().to_string();
    let cash = Uuid::now_v7().to_string();
    let payable = Uuid::now_v7().to_string();
    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','Main','MAIN-{book}','NGN','General','{tenant}',true,now());
INSERT INTO finance."Accounts" ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem","AllowNegativeBalance","CreatedAt","UpdatedAt")
VALUES
 ('{cash}','1000-{book}','Cash','Asset','NGN','{tenant}',false,false,now(),now()),
 ('{payable}','2000-{book}','Payable','Liability','NGN','{tenant}',false,false,now(),now());
"#
    );
    sqlx::raw_sql(&sql).execute(pool).await.expect("seed_basic");
    Seeded {
        tenant,
        book,
        cash,
        payable,
    }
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
) -> String {
    let id = Uuid::now_v7().to_string();
    let min_sql = match minimum_balance {
        Some(v) => format!("{v}::numeric"),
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
    "CreatedAt","UpdatedAt"
)
VALUES (
    '{id}','{code}','{name}','{account_type}','NGN',{org_sql},
    {is_system},{allow_negative},{allow_contra_normal},{min_sql},
    now(),now()
);
"#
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

fn valid_entry_payload(
    book: &str,
    debit_acct: &str,
    credit_acct: &str,
    reference: &str,
    amount: &str,
) -> serde_json::Value {
    json!({
        "bookId": book,
        "reference": reference,
        "description": "Integration test entry",
        // These fixtures post from accounts whose opening balance is seeded
        // directly by the test; the zero balance is incidental to the rule
        // under test, so only the debit-sufficiency guard is disabled.
        "checkBalance": false,
        "lines": [
            {
                "accountId": debit_acct,
                "amount": amount,
                "entryType": "Debit",
                "currency": "NGN"
            },
            {
                "accountId": credit_acct,
                "amount": amount,
                "entryType": "Credit",
                "currency": "NGN"
            }
        ]
    })
}

// ===========================================================================
// T-IDEM-010..016: Operational Idempotency
// ===========================================================================

#[tokio::test]
async fn t_idem_010_reverse_entry_twice_is_idempotent() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.cash, &s.payable, "IDEM-010-FUND", "100.00"),
        )
        .await
        .expect("fund cash");

    let entry = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.cash, &s.payable, "IDEM-010-ORIG", "50.00"),
        )
        .await
        .expect("record original");
    let entry_id = entry["id"].as_str().unwrap().to_owned();

    let rev_req = json!({
        "entryId": entry_id,
        "reason": "Duplicate posting"
    });
    let rev1 = ledger
        .call("journal.reverse_entry", rev_req.clone())
        .await
        .expect("first reversal");
    let rev2 = ledger
        .call("journal.reverse_entry", rev_req)
        .await
        .expect("second reversal");

    assert_eq!(rev1["id"], rev2["id"]);
    assert_eq!(rev1["sequence_number"], rev2["sequence_number"]);
    assert_eq!(rev1["sequence_number"], 3);
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 3);
    assert_eq!(max_sequence_number(store.pool(), &s.tenant).await, 3);

    let rev_rows = sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*)::bigint FROM finance."JournalEntries" WHERE "ReversedEntryId" = $1::uuid"#,
    )
    .bind(&entry_id)
    .fetch_one(store.pool())
    .await
    .expect("count reversal rows");
    assert_eq!(rev_rows, 1);
}

#[tokio::test]
async fn t_idem_011_close_period_twice_is_idempotent() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let cash = seed_account(
        store.pool(),
        &tenant,
        "1000",
        "Cash",
        "Asset",
        false,
        false,
        false,
        None,
    )
    .await;
    let revenue = seed_account(
        store.pool(),
        &tenant,
        "4000",
        "Sales",
        "Revenue",
        false,
        false,
        false,
        None,
    )
    .await;
    let _income_summary = seed_account(
        store.pool(),
        &tenant,
        "3000",
        "Income Summary",
        "Equity",
        false,
        true,
        true,
        None,
    )
    .await;
    let _retained_earnings = seed_account(
        store.pool(),
        &tenant,
        "3100",
        "Retained Earnings",
        "Equity",
        false,
        true,
        true,
        None,
    )
    .await;

    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": book,
                "reference": "IDEM-011-REV",
                "description": "March sale",
                "entryDate": "2026-03-15T12:00:00.0000000Z",
                // The cash account is not funded: this fixture only needs a
                // revenue row for the closing test.
                "checkBalance": false,
                "lines": [
                    { "accountId": cash, "amount": "100.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": revenue, "amount": "100.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        )
        .await
        .expect("record revenue entry");

    let close1 = ledger
        .call(
            "closing.close_period",
            json!({ "year": 2026, "month": 3, "bookId": book }),
        )
        .await
        .expect("first close_period");
    assert_eq!(close1["locked"], true);
    let first_entries = close1["entries"].as_array().expect("entries array");
    assert!(
        !first_entries.is_empty(),
        "first close must generate closing entries"
    );

    let count_after_first = journal_entry_count(store.pool(), &tenant).await;
    let seq_after_first = max_sequence_number(store.pool(), &tenant).await;

    let close2 = ledger
        .call(
            "closing.close_period",
            json!({ "year": 2026, "month": 3, "bookId": book }),
        )
        .await
        .expect("second close_period");
    assert_eq!(close2["locked"], true);
    assert_eq!(close2["entries"].as_array().unwrap().len(), 0);
    assert_eq!(
        journal_entry_count(store.pool(), &tenant).await,
        count_after_first
    );
    assert_eq!(
        max_sequence_number(store.pool(), &tenant).await,
        seq_after_first
    );
}

#[tokio::test]
async fn t_idem_012_duplicate_create_account_returns_conflict() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let req = json!({
        "code": "1010",
        "name": "Operating Cash",
        "account_type": "Asset",
        "currency": "NGN"
    });
    ledger
        .call("accounts.create_account", req.clone())
        .await
        .expect("first create_account");

    let err = ledger
        .call("accounts.create_account", req)
        .await
        .expect_err("duplicate create_account must fail");
    assert!(
        matches!(err, KoloError::Conflict(_)),
        "expected Conflict, got {err:?}"
    );

    let count = sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*)::bigint FROM finance."Accounts" WHERE "OrganisationId" = $1::uuid AND "Code" = '1010'"#,
    )
    .bind(&tenant)
    .fetch_one(store.pool())
    .await
    .expect("count accounts");
    assert_eq!(count, 1);
}

#[tokio::test]
async fn t_idem_013_duplicate_create_book_returns_conflict() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    let req = json!({
        "code": "MAIN",
        "name": "Main Book",
        "currency": "NGN"
    });
    ledger
        .call("books.create", req.clone())
        .await
        .expect("first books.create");

    let err = ledger
        .call("books.create", req)
        .await
        .expect_err("duplicate books.create must fail");
    assert!(
        matches!(err, KoloError::Conflict(_)),
        "expected Conflict, got {err:?}"
    );

    let count = sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*)::bigint FROM finance."Books" WHERE "OrganisationId" = $1::uuid AND "Code" = 'MAIN'"#,
    )
    .bind(&tenant)
    .fetch_one(store.pool())
    .await
    .expect("count books");
    assert_eq!(count, 1);
}

#[tokio::test]
async fn t_idem_014_to_016_periods_ensure_lock_unlock_idempotent() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());
    let ym = json!({ "year": 2026, "month": 4 });

    // T-IDEM-014: periods.ensure twice
    let e1 = ledger
        .call("periods.ensure", ym.clone())
        .await
        .expect("ensure 1");
    let e2 = ledger
        .call("periods.ensure", ym.clone())
        .await
        .expect("ensure 2");
    assert_eq!(e1["locked"], false);
    assert_eq!(e2["locked"], false);

    let period_rows = sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*)::bigint FROM finance."AccountingPeriods" WHERE "OrganisationId" = $1::uuid AND "Year" = 2026 AND "Month" = 4"#,
    )
    .bind(&tenant)
    .fetch_one(store.pool())
    .await
    .expect("count periods");
    assert_eq!(period_rows, 1);

    // T-IDEM-015: periods.lock twice
    let l1 = ledger
        .call("periods.lock", ym.clone())
        .await
        .expect("lock 1");
    let l2 = ledger
        .call("periods.lock", ym.clone())
        .await
        .expect("lock 2");
    assert_eq!(l1["locked"], true);
    assert_eq!(l2["locked"], true);

    let is_locked = sqlx::query_scalar::<_, bool>(
        r#"SELECT "IsLocked" FROM finance."AccountingPeriods" WHERE "OrganisationId" = $1::uuid AND "Year" = 2026 AND "Month" = 4"#,
    )
    .bind(&tenant)
    .fetch_one(store.pool())
    .await
    .expect("fetch IsLocked after lock");
    assert!(is_locked);

    // T-IDEM-016: periods.unlock twice
    let u1 = ledger
        .call("periods.unlock", ym.clone())
        .await
        .expect("unlock 1");
    let u2 = ledger.call("periods.unlock", ym).await.expect("unlock 2");
    assert_eq!(u1["locked"], false);
    assert_eq!(u2["locked"], false);

    let is_locked_after = sqlx::query_scalar::<_, bool>(
        r#"SELECT "IsLocked" FROM finance."AccountingPeriods" WHERE "OrganisationId" = $1::uuid AND "Year" = 2026 AND "Month" = 4"#,
    )
    .bind(&tenant)
    .fetch_one(store.pool())
    .await
    .expect("fetch IsLocked after unlock");
    assert!(!is_locked_after);
}

// ===========================================================================
// T-STATE-001..006: State Transitions & Read-Only Operations
// ===========================================================================

#[tokio::test]
async fn t_state_001_reversing_a_reversal_is_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let orig = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.cash, &s.payable, "STATE-001", "25.00"),
        )
        .await
        .expect("record orig");
    let rev = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": orig["id"], "reason": "Mistake" }),
        )
        .await
        .expect("reverse orig");

    let err = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": rev["id"], "reason": "Reverse reversal" }),
        )
        .await
        .expect_err("reversing a reversal must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 2);
}

#[tokio::test]
async fn t_state_002_reverse_missing_entry_returns_not_found() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let missing_id = Uuid::now_v7().to_string();
    let err = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": missing_id, "reason": "Does not exist" }),
        )
        .await
        .expect_err("missing entry must fail");
    assert!(
        matches!(err, KoloError::NotFound(_)),
        "expected NotFound, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_state_003_and_006_locked_period_blocks_normal_and_source_spoof() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    ledger
        .call("periods.ensure", json!({ "year": 2026, "month": 5 }))
        .await
        .expect("ensure period");
    ledger
        .call("periods.lock", json!({ "year": 2026, "month": 5 }))
        .await
        .expect("lock period");

    // T-STATE-003: normal posting to locked month -> PeriodLocked, 0 rows written
    let err = ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": s.book,
                "reference": "STATE-003-LOCKED",
                "description": "Should be blocked",
                "entryDate": "2026-05-10T10:00:00.0000000Z",
                "lines": [
                    { "accountId": s.cash, "amount": "10.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": s.payable, "amount": "10.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        )
        .await
        .expect_err("posting to locked period must fail");
    assert!(
        matches!(err, KoloError::PeriodLocked(_)),
        "expected PeriodLocked, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);

    // T-STATE-006: a caller-supplied source = "closing" is NOT an exemption.
    // The trusted PostingKind is Standard for journal.record_entry, so the
    // locked period still rejects the request and no row is written.
    let err = ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": s.book,
                "reference": "STATE-006-CLOSING",
                "description": "Forged closing source in locked period",
                "entryDate": "2026-05-10T10:00:00.0000000Z",
                "source": "closing",
                "lines": [
                    { "accountId": s.cash, "amount": "10.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": s.payable, "amount": "10.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        )
        .await
        .expect_err("source spoof must not bypass the period lock");
    assert!(
        matches!(err, KoloError::PeriodLocked(_)),
        "expected PeriodLocked, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_state_004_validate_entry_writes_zero_rows() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let res = ledger
        .call(
            "journal.validate_entry",
            valid_entry_payload(&s.book, &s.cash, &s.payable, "STATE-004", "42.00"),
        )
        .await
        .expect("validate_entry");
    assert_eq!(res["valid"], true);
    assert_eq!(res["lines"], 2);
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_state_005_next_sequence_number_does_not_consume() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let seq1 = ledger
        .call("journal.next_sequence_number", json!({}))
        .await
        .expect("next_sequence_number 1");
    let seq2 = ledger
        .call("journal.next_sequence_number", json!({}))
        .await
        .expect("next_sequence_number 2");
    assert_eq!(seq1["sequence_number"], 1);
    assert_eq!(seq2["sequence_number"], 1);
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);

    let entry = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.cash, &s.payable, "STATE-005", "10.00"),
        )
        .await
        .expect("record_entry");
    assert_eq!(entry["sequence_number"], 1);

    let seq3 = ledger
        .call("journal.next_sequence_number", json!({}))
        .await
        .expect("next_sequence_number 3");
    assert_eq!(seq3["sequence_number"], 2);
}

// ===========================================================================
// T-RULE-001..016: Accounting & Validation Rules
// ===========================================================================

#[tokio::test]
async fn t_rule_001_unbalanced_debits_ne_credits_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let err = ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": s.book,
                "reference": "RULE-001",
                "description": "Unbalanced",
                "lines": [
                    { "accountId": s.cash, "amount": "100.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": s.payable, "amount": "99.00", "entryType": "Credit", "currency": "NGN" }
                ]
            }),
        )
        .await
        .expect_err("unbalanced must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_rule_002_zero_amount_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let err = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.cash, &s.payable, "RULE-002", "0.00"),
        )
        .await
        .expect_err("zero amount must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_rule_003_negative_amount_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let err = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.cash, &s.payable, "RULE-003", "-10.00"),
        )
        .await
        .expect_err("negative amount must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_rule_004_mixed_currency_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let err = ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": s.book,
                "reference": "RULE-004",
                "description": "Mixed currency",
                "lines": [
                    { "accountId": s.cash, "amount": "10.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": s.payable, "amount": "10.00", "entryType": "Credit", "currency": "USD" }
                ]
            }),
        )
        .await
        .expect_err("mixed currency must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_rule_005_nine_dp_unquantised_amount_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let err = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.cash, &s.payable, "RULE-005", "10.123456789"),
        )
        .await
        .expect_err("9dp unquantised amount must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_rule_006_negative_balance_guard_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    // Crediting an Asset (Cash) from 0 with AllowNegativeBalance=false drives it negative.
    let err = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.payable, &s.cash, "RULE-006", "10.00"),
        )
        .await
        .expect_err("overdrawing ordinary account must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_rule_007_and_008_contra_normal_on_system_account_vs_opted_in() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let sys_asset = seed_account(
        store.pool(),
        &tenant,
        &format!("1001-{tenant}"),
        "System Cash",
        "Asset",
        true,  // is_system
        true,  // allow_negative
        false, // allow_contra_normal_posting = false
        None,
    )
    .await;
    let opted_in_asset = seed_account(
        store.pool(),
        &tenant,
        &format!("1002-{tenant}"),
        "OptedIn System Cash",
        "Asset",
        true, // is_system
        true, // allow_negative
        true, // allow_contra_normal_posting = true
        None,
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "2000",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
    )
    .await;

    let cfg = LedgerConfig {
        allow_system_account_posting: true,
        ..LedgerConfig::default()
    };
    let ledger = build_ledger(&store, &tenant, cfg);

    // T-RULE-007: crediting sys_asset (contra-normal on Asset) when allow_contra_normal_posting=false -> Validation, 0 rows
    let err = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&book, &payable, &sys_asset, "RULE-007", "15.00"),
        )
        .await
        .expect_err("contra-normal on system account must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 0);

    // T-RULE-008: crediting opted_in_asset (allow_contra_normal_posting=true) -> accepted
    ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&book, &payable, &opted_in_asset, "RULE-008", "15.00"),
        )
        .await
        .expect("contra-normal on opted-in account must succeed");
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 1);
}

#[tokio::test]
async fn t_rule_009_and_010_minimum_balance_floor_enforced() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let floored_cash = seed_account(
        store.pool(),
        &tenant,
        "1050",
        "Floored Cash",
        "Asset",
        false,
        false,
        true, // allow_contra_normal_posting must be true to trigger floor check
        Some("50.00"),
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "2050",
        "Payable",
        "Liability",
        false,
        true,
        false,
        None,
    )
    .await;

    let ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    // Fund floored_cash with 100.00 first
    ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&book, &floored_cash, &payable, "RULE-009-FUND", "100.00"),
        )
        .await
        .expect("fund floored cash");
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 1);

    // T-RULE-009: withdraw 60.00 -> projected balance 40.00 < floor 50.00 -> Validation, 0 new rows
    let err = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&book, &payable, &floored_cash, "RULE-009-BREACH", "60.00"),
        )
        .await
        .expect_err("breaching minimum balance floor must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 1);

    // T-RULE-010: withdraw 50.00 -> projected balance 50.00 == floor 50.00 -> accepted
    ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&book, &payable, &floored_cash, "RULE-010-OK", "50.00"),
        )
        .await
        .expect("staying at minimum balance floor must succeed");
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 2);
}

#[tokio::test]
async fn t_rule_011_to_013_system_account_posting_and_reversal() {
    let Some(store) = connect_store().await else {
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let book = seed_book(store.pool(), &tenant).await;
    let sys_cash = seed_account(
        store.pool(),
        &tenant,
        &format!("1099-{tenant}"),
        "System Header Cash",
        "Asset",
        true, // is_system
        true,
        true,
        None,
    )
    .await;
    let payable = seed_account(
        store.pool(),
        &tenant,
        "2099",
        "Payable",
        "Liability",
        false,
        true,
        true,
        None,
    )
    .await;

    let default_ledger = build_ledger(&store, &tenant, LedgerConfig::default());

    // T-RULE-011: default config (allow_system_account_posting = false) refuses system account posting
    let err = default_ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&book, &sys_cash, &payable, "RULE-011", "20.00"),
        )
        .await
        .expect_err("system account posting refused by default");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 0);

    // T-RULE-012: allow_system_account_posting = true accepts system account posting
    let allow_cfg = LedgerConfig {
        allow_system_account_posting: true,
        ..LedgerConfig::default()
    };
    let allow_ledger = build_ledger(&store, &tenant, allow_cfg);

    let posted = allow_ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&book, &sys_cash, &payable, "RULE-012", "20.00"),
        )
        .await
        .expect("system account posting allowed when opted in");
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 1);

    // T-RULE-013: reversal touching system account accepted even on default ledger
    let rev = default_ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": posted["id"], "reason": "Correction" }),
        )
        .await
        .expect("reversal touching system account must succeed");
    assert_eq!(rev["is_reversal"], true);
    assert_eq!(journal_entry_count(store.pool(), &tenant).await, 2);
}

#[tokio::test]
async fn t_rule_014_single_line_entry_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let err = ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": s.book,
                "reference": "RULE-014",
                "description": "Single line",
                "lines": [
                    { "accountId": s.cash, "amount": "10.00", "entryType": "Debit", "currency": "NGN" }
                ]
            }),
        )
        .await
        .expect_err("single line entry must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_rule_015_all_debits_no_credit_rejected() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());

    let err = ledger
        .call(
            "journal.record_entry",
            json!({
                "bookId": s.book,
                "reference": "RULE-015",
                "description": "No credit",
                "lines": [
                    { "accountId": s.cash, "amount": "10.00", "entryType": "Debit", "currency": "NGN" },
                    { "accountId": s.payable, "amount": "10.00", "entryType": "Debit", "currency": "NGN" }
                ]
            }),
        )
        .await
        .expect_err("all-debit entry must fail");
    assert!(
        matches!(err, KoloError::Validation(_)),
        "expected Validation, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}

#[tokio::test]
async fn t_rule_016_missing_account_returns_not_found() {
    let Some(store) = connect_store().await else {
        return;
    };
    let s = seed_basic(store.pool()).await;
    let ledger = build_ledger(&store, &s.tenant, LedgerConfig::default());
    let missing_account = Uuid::now_v7().to_string();

    let err = ledger
        .call(
            "journal.record_entry",
            valid_entry_payload(&s.book, &s.cash, &missing_account, "RULE-016", "10.00"),
        )
        .await
        .expect_err("missing account must fail");
    assert!(
        matches!(err, KoloError::NotFound(_)),
        "expected NotFound, got {err:?}"
    );
    assert_eq!(journal_entry_count(store.pool(), &s.tenant).await, 0);
}
