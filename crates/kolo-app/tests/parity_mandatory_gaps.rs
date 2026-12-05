//! Postgres-backed parity tests for the mandatory C# Findings gaps:
//! reversal guards (S06/S22), the legacy global chain (S10/S22), the account
//! policy controls (S27/S28) and book/period write rules.

// The legacy-chain tests hold one test-local mutex across awaits so two
// in-process tests cannot interleave their global sequence assertions.
#![allow(clippy::await_holding_lock, clippy::field_reassign_with_default)]

use std::sync::{Arc, Mutex, OnceLock};

use kolo_core::ports::{FixedClock, NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Principal, Timestamp};
use kolo_server::build_context;
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

const TEST_HMAC_KEY: &[u8] = b"kolo-parity-mandatory-hmac-key-0";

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

fn build_ledger(store: &PostgresStore, tenant: Option<&str>, config: LedgerConfig) -> Ledger {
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
    context.clock = Arc::new(FixedClock(
        Timestamp::parse_dotnet_o("2026-06-01T12:00:00.0000000Z").unwrap(),
    ));
    default_ledger(context).expect("default_ledger")
}

struct Seed {
    tenant: String,
    book: String,
    cash: String,
    equity: String,
    expense: String,
    counter: String,
}

async fn seed_tenant(store: &PostgresStore) -> Seed {
    let tenant = Uuid::now_v7().to_string();
    let book = Uuid::now_v7().to_string();
    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','Main','MAIN-{book}','NGN','General','{tenant}',true,now());
"#
    );
    sqlx::raw_sql(&sql)
        .execute(store.pool())
        .await
        .expect("seed book");
    Seed {
        cash: seed_account(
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
        .await,
        equity: seed_account(
            store.pool(),
            &tenant,
            "3000",
            "Equity",
            "Equity",
            false,
            false,
            false,
            None,
        )
        .await,
        expense: seed_account(
            store.pool(),
            &tenant,
            "5000",
            "Expense",
            "Expense",
            false,
            false,
            false,
            None,
        )
        .await,
        counter: seed_account(
            store.pool(),
            &tenant,
            "9999",
            "Counter",
            "Asset",
            false,
            true,
            false,
            None,
        )
        .await,
        tenant,
        book,
    }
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
    let min_sql = minimum_balance
        .map(|value| format!("{value}::numeric"))
        .unwrap_or_else(|| "NULL".to_owned());
    let org_sql = if is_system {
        "NULL".to_owned()
    } else {
        format!("'{tenant}'")
    };
    sqlx::raw_sql(&format!(
        r#"
INSERT INTO finance."Accounts" (
    "Id","Code","Name","Type","Currency","OrganisationId",
    "IsSystem","AllowNegativeBalance","AllowContraNormalPosting","MinimumBalance",
    "CreatedAt","UpdatedAt")
VALUES ('{id}','{code}','{name}','{account_type}','NGN',{org_sql},
        {is_system},{allow_negative},{allow_contra_normal},{min_sql},now(),now());
"#
    ))
    .execute(pool)
    .await
    .expect("seed account");
    id
}

/// Setup entry for the reversal/chain/floor fixtures in this file. Those
/// scenarios seed balances directly and are about another rule, so the
/// zero-balance debit is incidental and only the debit-sufficiency guard is
/// disabled. The new S22-B04 tests use [`checked_entry_payload`].
fn entry_payload(book: &str, debit: &str, credit: &str, reference: &str, amount: &str) -> Value {
    json!({
        "bookId": book,
        "reference": reference,
        "description": "parity fixture",
        "checkBalance": false,
        "lines": [
            { "accountId": debit, "amount": amount, "entryType": "Debit", "currency": "NGN" },
            { "accountId": credit, "amount": amount, "entryType": "Credit", "currency": "NGN" }
        ]
    })
}

/// Same shape with the default-on debit-sufficiency guard active.
fn checked_entry_payload(
    book: &str,
    debit: &str,
    credit: &str,
    reference: &str,
    amount: &str,
) -> Value {
    json!({
        "bookId": book,
        "reference": reference,
        "description": "parity fixture",
        "lines": [
            { "accountId": debit, "amount": amount, "entryType": "Debit", "currency": "NGN" },
            { "accountId": credit, "amount": amount, "entryType": "Credit", "currency": "NGN" }
        ]
    })
}

async fn record(ledger: &Ledger, payload: Value) -> Value {
    ledger
        .call("journal.record_entry", payload)
        .await
        .expect("record entry")
}

async fn reversal_count(pool: &PgPool, tenant: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*)::bigint FROM finance."JournalEntries"
           WHERE "OrganisationId" = $1::uuid AND "IsReversal""#,
    )
    .bind(tenant)
    .fetch_one(pool)
    .await
    .expect("count reversals")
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

/// Add a second book to a seeded tenant for the book-scoping fixture.
async fn seed_book(pool: &PgPool, tenant: &str, code: &str) -> String {
    let book = Uuid::now_v7().to_string();
    sqlx::raw_sql(&format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','{code}','{code}-{book}','NGN','General','{tenant}',true,now());
"#
    ))
    .execute(pool)
    .await
    .expect("seed book");
    book
}

/// Two debit lines on the same account plus the balancing credit.
fn multi_debit_payload(
    book: &str,
    debit: &str,
    credit: &str,
    reference: &str,
    first: &str,
    second: &str,
    total: &str,
) -> Value {
    json!({
        "bookId": book,
        "reference": reference,
        "description": "sufficiency fixture",
        "lines": [
            { "accountId": debit, "amount": first, "entryType": "Debit", "currency": "NGN" },
            { "accountId": debit, "amount": second, "entryType": "Debit", "currency": "NGN" },
            { "accountId": credit, "amount": total, "entryType": "Credit", "currency": "NGN" }
        ]
    })
}

// ------------------------------------------------------------------ logging

struct CapturingLogger;
static LOGS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
/// Serializes the two tests that mutate the shared legacy (null-organisation)
/// chain and asserts consecutive global sequence numbers.
static CHAIN_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn chain_guard() -> std::sync::MutexGuard<'static, ()> {
    CHAIN_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

async fn global_max_sequence(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        r#"SELECT COALESCE(MAX("SequenceNumber"), 0)::bigint FROM finance."JournalEntries""#,
    )
    .fetch_one(pool)
    .await
    .expect("global max sequence")
}

/// Insert a tenant-attributed entry above every existing sequence so the
/// legacy (null-organisation) tail must span tenants to see it.
async fn insert_tenant_sentinel(pool: &PgPool, tenant: &str, book: &str) -> i64 {
    let sequence = global_max_sequence(pool).await + 5;
    let id = Uuid::now_v7().to_string();
    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."JournalEntries"
           ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash",
            "SignatureVersion","IsReversal","BookId","OrganisationId","Source","CreatedByUserId","CreatedAt")
           VALUES ('{id}', now(), 'SENTINEL-{id}', 'sentinel', {sequence}, 'GENESIS', '{hash}',
                   'HMAC-SHA256-v3', false, '{book}', '{tenant}', 'system', 'sentinel', now());"#,
        hash = "ab".repeat(32)
    ))
    .execute(pool)
    .await
    .expect("insert sentinel entry");
    sequence
}

impl log::Log for CapturingLogger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        if let Some(buffer) = LOGS.get() {
            buffer.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

fn capture_logs() -> &'static Mutex<Vec<String>> {
    let buffer = LOGS.get_or_init(|| Mutex::new(Vec::new()));
    let _ = log::set_boxed_logger(Box::new(CapturingLogger));
    log::set_max_level(log::LevelFilter::Warn);
    buffer
}

// ------------------------------------------------------- reversal guards

#[tokio::test]
async fn t_s06_b03_negative_reversal_is_annotated_and_logged() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let logs = capture_logs();
    logs.lock().unwrap().clear();
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    let original = record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            "S06-B03-ORIG",
            "500.00",
        ),
    )
    .await;
    record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.expense,
            &seed.cash,
            "S06-B03-SPEND",
            "400.00",
        ),
    )
    .await;

    let reversal = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": original["id"], "reason": "customer refunded" }),
        )
        .await
        .expect("default mode annotates instead of refusing");

    let reason = reversal["reversal_reason"].as_str().unwrap_or_default();
    assert!(reason.contains("reversal-guard"), "{reason}");
    assert!(
        reason.contains(&format!("account {} (Asset) would be -400", seed.cash)),
        "{reason}"
    );
    let captured = logs.lock().unwrap().join("\n");
    assert!(captured.contains("would drive account"), "{captured}");
}

#[tokio::test]
async fn t_s06_b04_strict_negative_reversal_writes_zero_rows() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let mut config = LedgerConfig::default();
    config.reversal_enforces_non_negative_balance = true;
    let ledger = build_ledger(&store, Some(&seed.tenant), config);

    let original = record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            "S06-B04-ORIG",
            "500.00",
        ),
    )
    .await;
    record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.expense,
            &seed.cash,
            "S06-B04-SPEND",
            "400.00",
        ),
    )
    .await;

    let error = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": original["id"], "reason": "customer refunded" }),
        )
        .await
        .expect_err("strict mode must refuse");
    assert!(matches!(error, KoloError::Validation(_)), "{error:?}");
    assert_eq!(reversal_count(store.pool(), &seed.tenant).await, 0);
}

#[tokio::test]
async fn t_s06_b05_non_negative_reversal_is_unannotated() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let mut config = LedgerConfig::default();
    config.reversal_enforces_non_negative_balance = true;
    let ledger = build_ledger(&store, Some(&seed.tenant), config);

    let original = record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            "S06-B05-ORIG",
            "1000.00",
        ),
    )
    .await;
    let reversal = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": original["id"], "reason": "posted in error" }),
        )
        .await
        .expect("a non-negative reversal is accepted");
    assert_eq!(reversal["reversal_reason"], "posted in error");
}

#[tokio::test]
async fn t_s22_b05_reversal_guard_default_and_strict() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let default_ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    let original = record(
        &default_ledger,
        entry_payload(&seed.book, &seed.cash, &seed.equity, "S22-B05-A", "500.00"),
    )
    .await;
    record(
        &default_ledger,
        entry_payload(&seed.book, &seed.expense, &seed.cash, "S22-B05-B", "400.00"),
    )
    .await;
    let annotated = default_ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": original["id"], "reason": "customer refunded" }),
        )
        .await
        .expect("default mode accepts with annotation");
    assert!(annotated["reversal_reason"]
        .as_str()
        .unwrap_or_default()
        .contains("reversal-guard"));

    let strict_seed = seed_tenant(&store).await;
    let mut strict_config = LedgerConfig::default();
    strict_config.reversal_enforces_non_negative_balance = true;
    let strict_ledger = build_ledger(&store, Some(&strict_seed.tenant), strict_config);
    let second = record(
        &strict_ledger,
        entry_payload(
            &strict_seed.book,
            &strict_seed.cash,
            &strict_seed.equity,
            "S22-B05-C",
            "500.00",
        ),
    )
    .await;
    record(
        &strict_ledger,
        entry_payload(
            &strict_seed.book,
            &strict_seed.expense,
            &strict_seed.cash,
            "S22-B05-D",
            "400.00",
        ),
    )
    .await;
    let error = strict_ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": second["id"], "reason": "customer refunded" }),
        )
        .await
        .expect_err("strict mode refuses");
    assert!(matches!(error, KoloError::Validation(_)), "{error:?}");
}

#[tokio::test]
async fn t_s22_b07_contra_normal_system_reversal_throws() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let suffix = Uuid::now_v7().simple().to_string();
    let system_cash = seed_account(
        store.pool(),
        &seed.tenant,
        &format!("SYSCASH-{suffix}"),
        "System cash",
        "Asset",
        true,
        true,
        false,
        None,
    )
    .await;
    let mut config = LedgerConfig::default();
    config.allow_system_account_posting = true;
    let ledger = build_ledger(&store, Some(&seed.tenant), config);

    let original = record(
        &ledger,
        entry_payload(&seed.book, &system_cash, &seed.counter, "S22-B07", "100.00"),
    )
    .await;
    let error = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": original["id"], "reason": "posted in error" }),
        )
        .await
        .expect_err("a system account may not be moved contra-normal by a reversal");
    assert!(matches!(error, KoloError::Validation(_)), "{error:?}");
}

// ------------------------------------------- S22-B04: debit sufficiency

#[tokio::test]
async fn t_s22_b04_unfunded_debit_is_refused_with_zero_rows() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    let error = ledger
        .call(
            "journal.record_entry",
            checked_entry_payload(
                &seed.book,
                &seed.cash,
                &seed.equity,
                "S22-B04-UNFUNDED",
                "50.00",
            ),
        )
        .await
        .expect_err("an unfunded debit is refused");

    assert_eq!(error.code(), "validation_failed");
    let message = error.to_string();
    assert!(message.contains("insufficient balance"), "{message}");
    assert!(message.contains(&seed.cash), "{message}");
    assert!(message.contains("Current: 0"), "{message}");
    assert!(message.contains("Required: 50"), "{message}");
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 0);
}

#[tokio::test]
async fn t_s22_b04_funded_debit_is_accepted() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    // Opening balance for the fixture; the guard cannot fund the first
    // movement from nothing, so this setup entry is explicit about that.
    record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            "S22-B04-FUND",
            "100.00",
        ),
    )
    .await;

    let posted = record(
        &ledger,
        checked_entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            "S22-B04-SPEND",
            "40.00",
        ),
    )
    .await;
    assert!(posted["id"].is_string(), "{posted}");
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 2);
}

#[tokio::test]
async fn t_s22_b04_book_scoped_sufficiency_requires_the_entries_book() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let petty_cash_book = seed_book(store.pool(), &seed.tenant, "PC").await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    // All the cash sits in the tenant's main book.
    record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            "S22-B04-GL-FUNDS",
            "100.00",
        ),
    )
    .await;

    let refused = ledger
        .call(
            "journal.record_entry",
            checked_entry_payload(
                &petty_cash_book,
                &seed.cash,
                &seed.equity,
                "S22-B04-PC-DEBIT",
                "50.00",
            ),
        )
        .await
        .expect_err("another book's cash must not fund this debit");
    assert_eq!(refused.code(), "validation_failed");
    assert!(
        refused.to_string().contains("insufficient balance"),
        "{refused}"
    );
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 1);

    // The documented pre-0.2.1 escape hatch: aggregate funding.
    let mut aggregate_config = LedgerConfig::default();
    aggregate_config.book_scoped_balance_checks = false;
    let aggregate_ledger = build_ledger(&store, Some(&seed.tenant), aggregate_config);
    let posted = record(
        &aggregate_ledger,
        checked_entry_payload(
            &petty_cash_book,
            &seed.cash,
            &seed.equity,
            "S22-B04-PC-DEBIT",
            "50.00",
        ),
    )
    .await;
    assert_eq!(posted["book_id"].as_str(), Some(petty_cash_book.as_str()));
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 2);
}

#[tokio::test]
async fn t_s22_b04_contra_normal_opt_in_is_exempt_from_the_debit_check() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let opted_in = seed_account(
        store.pool(),
        &seed.tenant,
        "2200",
        "Contra liability",
        "Liability",
        false,
        false,
        true,
        None,
    )
    .await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    // `counter` allows a negative asset balance, so only the opted-in
    // liability's unfunded debit is under test.
    let posted = record(
        &ledger,
        checked_entry_payload(
            &seed.book,
            &opted_in,
            &seed.counter,
            "S22-B04-OPT-IN",
            "100.00",
        ),
    )
    .await;
    assert!(posted["id"].is_string(), "{posted}");
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 1);
}

#[tokio::test]
async fn t_s22_b04_multiple_debit_lines_are_summed() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            "S22-B04-MULTI-FUND",
            "100.00",
        ),
    )
    .await;

    let refused = ledger
        .call(
            "journal.record_entry",
            multi_debit_payload(
                &seed.book,
                &seed.cash,
                &seed.equity,
                "S22-B04-MULTI-OVER",
                "60.00",
                "50.00",
                "110.00",
            ),
        )
        .await
        .expect_err("60 + 50 exceeds the 100 already held");
    assert_eq!(refused.code(), "validation_failed");
    assert!(
        refused.to_string().contains("Required: 110"),
        "the guard must sum the account's debit lines: {refused}"
    );
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 1);

    let posted = record(
        &ledger,
        multi_debit_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            "S22-B04-MULTI-OK",
            "60.00",
            "40.00",
            "100.00",
        ),
    )
    .await;
    assert!(posted["id"].is_string(), "{posted}");
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 2);
}

#[tokio::test]
async fn t_s22_b04_check_balance_false_bypasses_only_the_sufficiency_rule() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    let mut bypass = checked_entry_payload(
        &seed.book,
        &seed.cash,
        &seed.equity,
        "S22-B04-BYPASS",
        "100.00",
    );
    bypass["checkBalance"] = json!(false);
    let posted = record(&ledger, bypass).await;
    assert!(posted["id"].is_string(), "{posted}");
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 1);

    // Disable only the funding rule: the new posting does not violate it (the
    // account now holds 100), but narrowing the side policy still refuses the
    // debit, so `checkBalance: false` cannot bypass unrelated rules.
    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": seed.cash, "allowedPostingSides": "CreditOnly" }),
        )
        .await
        .expect("narrow the posting sides");
    let mut policy_bypass = checked_entry_payload(
        &seed.book,
        &seed.cash,
        &seed.equity,
        "S22-B04-BYPASS-POLICY",
        "1.00",
    );
    policy_bypass["checkBalance"] = json!(false);
    let refused = ledger
        .call("journal.record_entry", policy_bypass)
        .await
        .expect_err("the posting-side policy still applies");
    assert_eq!(refused.code(), "validation_failed");
    assert!(
        refused
            .to_string()
            .contains("does not permit Debit postings"),
        "{refused}"
    );
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 1);
}

#[tokio::test]
async fn t_s22_b04_forged_closing_source_does_not_bypass_the_check() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    let mut forged = checked_entry_payload(
        &seed.book,
        &seed.cash,
        &seed.equity,
        "S22-B04-FORGED-CLOSING",
        "25.00",
    );
    forged["source"] = json!("closing");

    let refused = ledger
        .call("journal.record_entry", forged)
        .await
        .expect_err("the caller's source string is not a funding exemption");
    assert_eq!(refused.code(), "validation_failed");
    assert!(
        refused.to_string().contains("insufficient balance"),
        "{refused}"
    );
    assert_eq!(entry_count(store.pool(), &seed.tenant).await, 0);
}

// ---------------------------------------------------- legacy global chain

#[tokio::test]
async fn t_s22_b02_null_tenant_sequence_uses_global_chain() {
    let Some(store) = connect_store().await else {
        return;
    };
    let _chain = chain_guard();
    let seed = seed_tenant(&store).await;
    let tenant_ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());
    record(
        &tenant_ledger,
        entry_payload(&seed.book, &seed.cash, &seed.equity, "TENANT-1", "10.00"),
    )
    .await;
    record(
        &tenant_ledger,
        entry_payload(&seed.book, &seed.cash, &seed.equity, "TENANT-2", "10.00"),
    )
    .await;
    let sentinel =
        insert_tenant_sentinel(store.pool(), &Uuid::now_v7().to_string(), &seed.book).await;
    let suffix = Uuid::now_v7().simple().to_string();
    let global_cash = seed_account(
        store.pool(),
        &seed.tenant,
        &format!("GLOBALCASH-{suffix}"),
        "Global cash",
        "Asset",
        true,
        true,
        false,
        None,
    )
    .await;
    let global_equity = seed_account(
        store.pool(),
        &seed.tenant,
        &format!("GLOBALEQ-{suffix}"),
        "Global equity",
        "Equity",
        true,
        false,
        false,
        None,
    )
    .await;
    let mut config = LedgerConfig::default();
    config.allow_system_account_posting = true;
    let null_ledger = build_ledger(&store, None, config);

    let entry = record(
        &null_ledger,
        entry_payload(
            &seed.book,
            &global_cash,
            &global_equity,
            &format!("GLOBAL-{suffix}"),
            "5.00",
        ),
    )
    .await;
    assert_eq!(
        entry["sequence_number"],
        sentinel + 1,
        "the null-tenant chain continues from the highest entry of any tenant"
    );
}

#[tokio::test]
async fn t_s10_b03_single_tenant_host_keeps_one_global_chain() {
    let Some(store) = connect_store().await else {
        return;
    };
    let _chain = chain_guard();
    let seed = seed_tenant(&store).await;
    let sentinel =
        insert_tenant_sentinel(store.pool(), &Uuid::now_v7().to_string(), &seed.book).await;
    let suffix = Uuid::now_v7().simple().to_string();
    let cash = seed_account(
        store.pool(),
        &seed.tenant,
        &format!("GLOBAL-A-{suffix}"),
        "Global A",
        "Asset",
        true,
        true,
        false,
        None,
    )
    .await;
    let equity = seed_account(
        store.pool(),
        &seed.tenant,
        &format!("GLOBAL-B-{suffix}"),
        "Global B",
        "Equity",
        true,
        false,
        false,
        None,
    )
    .await;
    let mut config = LedgerConfig::default();
    config.allow_system_account_posting = true;
    let ledger = build_ledger(&store, None, config);

    let first = record(
        &ledger,
        entry_payload(&seed.book, &cash, &equity, &format!("G-{suffix}-1"), "1.00"),
    )
    .await;
    let second = record(
        &ledger,
        entry_payload(&seed.book, &cash, &equity, &format!("G-{suffix}-2"), "1.00"),
    )
    .await;
    let third = record(
        &ledger,
        entry_payload(&seed.book, &cash, &equity, &format!("G-{suffix}-3"), "1.00"),
    )
    .await;

    assert_eq!(
        first["sequence_number"],
        sentinel + 1,
        "the legacy chain spans every entry"
    );
    assert!(first["organisation_id"].is_null());
    assert_eq!(second["sequence_number"], sentinel + 2);
    assert_eq!(second["previous_hash"], first["hash"]);
    assert_eq!(third["sequence_number"], sentinel + 3);
    assert_eq!(third["previous_hash"], second["hash"]);
}

#[tokio::test]
async fn t_s10_b04_tenant_scoping_disabled_reproduces_global_chain() {
    let Some(store) = connect_store().await else {
        return;
    };
    let _chain = chain_guard();
    let seed = seed_tenant(&store).await;
    let mut config = LedgerConfig::default();
    config.use_tenant_scoped_ledger = false;
    let ledger = build_ledger(&store, Some(&seed.tenant), config);
    let baseline = global_max_sequence(store.pool()).await;

    let suffix = Uuid::now_v7().simple().to_string();
    let first = record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            &format!("A-{suffix}-1"),
            "10.00",
        ),
    )
    .await;
    let second = record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.cash,
            &seed.equity,
            &format!("A-{suffix}-2"),
            "10.00",
        ),
    )
    .await;

    assert!(first["organisation_id"].is_null(), "tenancy is opt-out");
    assert!(second["organisation_id"].is_null());
    assert_eq!(first["sequence_number"], baseline + 1);
    assert_eq!(second["sequence_number"], baseline + 2);
    assert_eq!(second["previous_hash"], first["hash"]);
}

// ------------------------------------------------ book and period write rules

#[tokio::test]
async fn t_s22_b08_reversal_into_locked_month_is_refused() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());
    let original = record(
        &ledger,
        entry_payload(&seed.book, &seed.cash, &seed.equity, "NOW-1", "100.00"),
    )
    .await;

    ledger
        .call("periods.ensure", json!({ "year": 2026, "month": 6 }))
        .await
        .expect("ensure period");
    ledger
        .call("periods.lock", json!({ "year": 2026, "month": 6 }))
        .await
        .expect("lock period");

    let error = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": original["id"], "reason": "posted in error" }),
        )
        .await
        .expect_err("a reversal is dated now and is refused in a locked month");
    assert!(matches!(error, KoloError::PeriodLocked(_)), "{error:?}");
}

// ------------------------------------------------------- account controls

#[tokio::test]
async fn t_s27_b06_replay_under_opt_in_writes_once() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let liability = seed_account(
        store.pool(),
        &seed.tenant,
        "2200",
        "Payable",
        "Liability",
        false,
        false,
        true,
        None,
    )
    .await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());
    let payload = entry_payload(
        &seed.book,
        &liability,
        &seed.counter,
        "IDEMPOTENT-CONTRA",
        "100.00",
    );

    let first = record(&ledger, payload.clone()).await;
    let second = record(&ledger, payload).await;
    assert_eq!(second["id"], first["id"]);
    assert_eq!(second["sequence_number"], first["sequence_number"]);
    let count: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM finance."JournalEntries"
           WHERE "Reference" = 'IDEMPOTENT-CONTRA' AND "OrganisationId" = $1::uuid"#,
    )
    .bind(&seed.tenant)
    .fetch_one(store.pool())
    .await
    .expect("count rows");
    assert_eq!(count, 1);
}

#[tokio::test]
async fn t_s27_b05_opt_in_round_trips_and_disable_guard() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    let created = ledger
        .call(
            "accounts.create_account",
            json!({
                "code": "2210",
                "name": "Contra-normal payable",
                "accountType": "Liability",
                "currency": "NGN",
                "allowContraNormalPosting": true
            }),
        )
        .await
        .expect("create opted-in account");
    let account_id = created["id"].as_str().expect("id").to_owned();
    assert_eq!(created["allow_contra_normal_posting"], true);

    // A contra (debit) line on a liability pins the opt-in.
    record(
        &ledger,
        entry_payload(
            &seed.book,
            &account_id,
            &seed.counter,
            "CONTRA-LINE",
            "100.00",
        ),
    )
    .await;
    let error = ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": account_id, "allowContraNormalPosting": false }),
        )
        .await
        .expect_err("disabling with a contra line must be refused");
    assert!(matches!(error, KoloError::Validation(_)), "{error:?}");

    // A normal-side-only account may be disabled.
    let normal = ledger
        .call(
            "accounts.create_account",
            json!({
                "code": "2211",
                "name": "Normal payable",
                "accountType": "Liability",
                "currency": "NGN",
                "allowContraNormalPosting": true
            }),
        )
        .await
        .expect("create second account");
    let normal_id = normal["id"].as_str().expect("id").to_owned();
    record(
        &ledger,
        entry_payload(
            &seed.book,
            &seed.counter,
            &normal_id,
            "NORMAL-LINE",
            "100.00",
        ),
    )
    .await;
    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": normal_id, "allowContraNormalPosting": false }),
        )
        .await
        .expect("disabling without a contra line is allowed");
}

#[tokio::test]
async fn t_s28_b03_floor_round_trips_and_enforced() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());
    let created = ledger
        .call(
            "accounts.create_account",
            json!({
                "code": "2214",
                "name": "Merchant payable",
                "accountType": "Liability",
                "currency": "NGN",
                "allowContraNormalPosting": true,
                "minimumBalance": "-250"
            }),
        )
        .await
        .expect("create with floor");
    let liability = created["id"].as_str().expect("id").to_owned();

    record(
        &ledger,
        entry_payload(&seed.book, &liability, &seed.counter, "FLOOR-OK", "250.00"),
    )
    .await;
    let error = ledger
        .call(
            "journal.record_entry",
            entry_payload(
                &seed.book,
                &liability,
                &seed.counter,
                "FLOOR-BREACH",
                "50.00",
            ),
        )
        .await
        .expect_err("the floor refuses one more debit");
    assert!(matches!(error, KoloError::Validation(_)), "{error:?}");
}

#[tokio::test]
async fn t_s28_b04_reversal_breach_of_floor_refused() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let liability = seed_account(
        store.pool(),
        &seed.tenant,
        "2215",
        "Floored payable",
        "Liability",
        false,
        false,
        true,
        Some("-250"),
    )
    .await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());

    record(
        &ledger,
        entry_payload(&seed.book, &liability, &seed.counter, "REV-A", "240.00"),
    )
    .await;
    let lift = record(
        &ledger,
        entry_payload(&seed.book, &seed.counter, &liability, "REV-B", "100.00"),
    )
    .await;
    record(
        &ledger,
        entry_payload(&seed.book, &liability, &seed.counter, "REV-C", "100.00"),
    )
    .await;

    let error = ledger
        .call(
            "journal.reverse_entry",
            json!({ "entryId": lift["id"], "reason": "posted in error" }),
        )
        .await
        .expect_err("the reversal would take the account below its floor");
    assert!(matches!(error, KoloError::Validation(_)), "{error:?}");
}

#[tokio::test]
async fn t_s28_b05_floor_mutation_rules() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());
    let created = ledger
        .call(
            "accounts.create_account",
            json!({
                "code": "2216",
                "name": "Mutation payable",
                "accountType": "Liability",
                "currency": "NGN",
                "allowContraNormalPosting": true,
                "minimumBalance": "-1000"
            }),
        )
        .await
        .expect("create");
    let liability = created["id"].as_str().expect("id").to_owned();
    record(
        &ledger,
        entry_payload(&seed.book, &liability, &seed.counter, "MUTATE", "100.00"),
    )
    .await;

    let error = ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": liability, "minimumBalance": "-50" }),
        )
        .await
        .expect_err("a floor above the current balance is refused");
    let message = error.to_string();
    assert!(
        message.contains("-100") && message.contains("-50"),
        "{message}"
    );

    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": liability, "minimumBalance": "-500" }),
        )
        .await
        .expect("lowering is allowed");
    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": liability, "clearMinimumBalance": true }),
        )
        .await
        .expect("clearing is allowed");

    // Enabling the opt-in activates the stored floor.
    let inert = ledger
        .call(
            "accounts.create_account",
            json!({
                "code": "2217",
                "name": "Inert payable",
                "accountType": "Liability",
                "currency": "NGN",
                "allowNegativeBalance": true
            }),
        )
        .await
        .expect("create inert");
    let inert_id = inert["id"].as_str().expect("id").to_owned();
    record(
        &ledger,
        entry_payload(
            &seed.book,
            &inert_id,
            &seed.counter,
            "ENABLE-FLOOR",
            "100.00",
        ),
    )
    .await;
    ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": inert_id, "minimumBalance": "-50" }),
        )
        .await
        .expect("a floor on a non-opted-in account is stored but inert");
    let error = ledger
        .call(
            "accounts.update_account",
            json!({ "accountId": inert_id, "allowContraNormalPosting": true }),
        )
        .await
        .expect_err("enabling the opt-in below the floor is refused");
    assert!(matches!(error, KoloError::Validation(_)), "{error:?}");
}

#[tokio::test]
async fn t_s28_b06_create_account_persists_floor() {
    let Some(store) = connect_store().await else {
        return;
    };
    let seed = seed_tenant(&store).await;
    let ledger = build_ledger(&store, Some(&seed.tenant), LedgerConfig::default());
    let created = ledger
        .call(
            "accounts.create_account",
            json!({
                "code": "2218",
                "name": "Persisted floor",
                "accountType": "Liability",
                "currency": "NGN",
                "allowContraNormalPosting": true,
                "minimumBalance": "-250000"
            }),
        )
        .await
        .expect("create");
    let account_id = created["id"].as_str().expect("id").to_owned();

    let stored: Option<String> = sqlx::query_scalar(
        r#"SELECT "MinimumBalance"::text FROM finance."Accounts" WHERE "Id" = $1::uuid"#,
    )
    .bind(&account_id)
    .fetch_one(store.pool())
    .await
    .expect("read floor");
    assert_eq!(stored.as_deref(), Some("-250000.00000000"));
}
