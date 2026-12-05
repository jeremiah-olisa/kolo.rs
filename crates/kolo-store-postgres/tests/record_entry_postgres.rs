//! PostgreSQL write-path integration test.
//!
//! ```bash
//! KOLO_TEST_DATABASE_URL=postgres://postgres:pg@localhost:5432/postgres \
//!   cargo test -p kolo-store-postgres --test record_entry_postgres -- --nocapture
//! ```

use std::collections::BTreeMap;
use std::sync::OnceLock;

use kolo_core::hash::{compute_entry_hash_v3, GENESIS_HASH};
use kolo_core::ports::{
    JournalStore, LedgerAuditStore, LedgerReadStore, NewJournalEntry, NewJournalLine, PostingKind,
    StaticHashKeyProvider,
};
use kolo_core::reads::{JournalFilter, JournalPageRequest, JournalSortField, SortDirection};
use kolo_core::records::recompute_entry_balances;
use kolo_core::{LedgerId, Money, Timestamp};
use kolo_store_postgres::PostgresStore;
use uuid::Uuid;

static DB_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

async fn serial() -> tokio::sync::MutexGuard<'static, ()> {
    DB_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

fn id(text: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(text).expect("valid fixture GUID")
}

fn money(text: &str) -> Money {
    text.parse().expect("decimal money")
}

#[tokio::test]
async fn record_entry_allocates_sequence_chains_hash_and_writes_balances() {
    let _guard = serial().await;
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

    let key = b"kolo-integration-hmac-key-000000";
    let first = store
        .record_entry(posting(&tenant, &book, &cash, &payable, "10.00", 1), key)
        .await
        .expect("first entry");
    assert_eq!(first.sequence_number, 1);
    assert_eq!(first.previous_hash, GENESIS_HASH);
    assert_eq!(first.lines.len(), 2);
    for line in &first.lines {
        assert_eq!(line.balance_before.format_f8(), "0.00000000");
        assert_eq!(line.balance_after.format_f8(), "10.00000000");
        assert!(line.account_type.is_some());
    }

    let first_hash = stored_hash(store.pool(), &tenant, 1).await;
    assert_eq!(first_hash, compute_entry_hash_v3(&first, key));

    let filtered = store
        .list_journal_entries(JournalPageRequest {
            filter: JournalFilter {
                organisation_id: Some(id(&tenant)),
                metadata_key: Some("note".to_owned()),
                metadata_value: Some("ok".to_owned()),
                ..JournalFilter::default()
            },
            sort: JournalSortField::SequenceNumber,
            direction: SortDirection::Ascending,
            page_size: 20,
            reference_cursor: None,
        })
        .await
        .expect("metadata filter");
    assert_eq!(filtered.total_count, 1);

    let second = store
        .record_entry(posting(&tenant, &book, &cash, &payable, "5.00", 2), key)
        .await
        .expect("second entry");
    assert_eq!(second.sequence_number, 2);
    assert_eq!(second.previous_hash, first_hash);
    let cash_line = second
        .lines
        .iter()
        .find(|line| line.is_debit)
        .expect("debit line");
    assert_eq!(cash_line.balance_before.format_f8(), "10.00000000");
    assert_eq!(cash_line.balance_after.format_f8(), "15.00000000");

    let report = recompute_entry_balances(&[first.clone(), second.clone()]).expect("recompute");
    assert_eq!(report.lines_checked, 4);
    assert!(report.drift.is_empty());

    let audit = store
        .audit_integrity(
            Some(id(&tenant)),
            &StaticHashKeyProvider::new(Some("dev-key".to_owned()), key.to_vec()),
        )
        .await
        .expect("audit integrity");
    assert!(audit.ok(), "{audit:?}");
    assert_eq!(audit.entries_checked, 2);
    assert_eq!(audit.lines_checked, 4);
}

#[tokio::test]
async fn audit_integrity_detects_a_tampered_hash() {
    let _guard = serial().await;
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

    let key = b"kolo-integration-hmac-key-000000";
    store
        .record_entry(posting(&tenant, &book, &cash, &payable, "10.00", 1), key)
        .await
        .expect("entry");

    // Simulate an out-of-band mutation with triggers bypassed; the audit must
    // detect it rather than silently trusting the stored hash.
    let mut tx = store.pool().begin().await.expect("tamper tx");
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .expect("bypass triggers");
    sqlx::query(
        r#"UPDATE finance."JournalEntries" SET "Hash" = repeat('f',64)
           WHERE "OrganisationId" = $1::uuid AND "SequenceNumber" = 1"#,
    )
    .bind(&tenant)
    .execute(&mut *tx)
    .await
    .expect("tamper hash");
    tx.commit().await.expect("commit tamper");

    let audit = store
        .audit_integrity(
            Some(id(&tenant)),
            &StaticHashKeyProvider::new(Some("dev-key".to_owned()), key.to_vec()),
        )
        .await
        .expect("audit");
    assert!(!audit.ok());
    assert!(audit
        .failures
        .iter()
        .any(|failure| failure.kind == kolo_core::audit::AuditFailureKind::HashMismatch));
}

#[tokio::test]
async fn two_hundred_persisted_rows_recompute_to_the_same_hash() {
    let _guard = serial().await;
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

    let key = b"kolo-integration-hmac-key-000000";
    let mut entries = Vec::with_capacity(200);
    for marker in 1..=200i64 {
        entries.push(
            store
                .record_entry(
                    posting(&tenant, &book, &cash, &payable, "1.00", marker),
                    key,
                )
                .await
                .unwrap_or_else(|error| panic!("entry {marker}: {error}")),
        );
    }

    for entry in &entries {
        let stored = stored_hash(store.pool(), &tenant, entry.sequence_number).await;
        assert_eq!(
            stored,
            compute_entry_hash_v3(entry, key),
            "row {} did not round-trip",
            entry.sequence_number
        );
    }

    let report = recompute_entry_balances(&entries).expect("recompute 200");
    assert_eq!(report.lines_checked, 400);
    assert!(report.drift.is_empty(), "drift: {:?}", report.drift);
    assert_eq!(entries.last().unwrap().sequence_number, 200);
    let last_cash = entries
        .last()
        .unwrap()
        .lines
        .iter()
        .find(|line| line.is_debit)
        .unwrap();
    assert_eq!(last_cash.balance_after.format_f8(), "200.00000000");
}

#[tokio::test]
async fn nine_decimal_place_amounts_are_rejected_by_the_store() {
    let _guard = serial().await;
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

    let error = store
        .record_entry(
            posting(&tenant, &book, &cash, &payable, "10.000000001", 1),
            b"kolo-integration-hmac-key-000000",
        )
        .await
        .expect_err("9dp amount must be rejected before insert");
    assert!(error.to_string().contains("8 decimal"));
}

fn posting(
    tenant: &str,
    book: &str,
    cash: &str,
    payable: &str,
    amount: &str,
    marker: i64,
) -> NewJournalEntry {
    NewJournalEntry {
        organisation_id: Some(id(tenant)),
        book_id: id(book),
        reference: format!("INV-{marker:04}"),
        description: "integration posting".to_owned(),
        entry_date: Timestamp::from_unix_nanos(1_700_000_000_000_000_000),
        created_at: Timestamp::from_unix_nanos(1_700_000_001_000_000_000),
        source: "API".to_owned(),
        created_by_user_id: "u-1".to_owned(),
        created_by_user_name: Some("User One".to_owned()),
        correlation_id: None,
        request_ip: None,
        user_agent: None,
        metadata: Some(BTreeMap::from([("note".to_owned(), "ok".to_owned())])),
        approved_by_user_id: None,
        approved_at: None,
        key_id: Some("dev-key".to_owned()),
        is_reversal: false,
        reversed_entry_id: None,
        reversal_reason: None,
        allow_system_accounts: false,
        enforce_non_negative_reversal: false,
        posting_kind: PostingKind::Standard,
        check_balance: false,
        book_scoped_balance_checks: true,
        lines: vec![
            NewJournalLine {
                account_id: id(cash),
                amount: money(amount),
                is_debit: true,
                currency: "NGN".to_owned(),
                description: None,
                metadata_json: None,
            },
            NewJournalLine {
                account_id: id(payable),
                amount: money(amount),
                is_debit: false,
                currency: "NGN".to_owned(),
                description: None,
                metadata_json: None,
            },
        ],
    }
}

#[tokio::test]
async fn system_accounts_are_refused_unless_the_host_opts_in() {
    let _guard = serial().await;
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant = Uuid::now_v7().to_string();
    let book = Uuid::now_v7().to_string();
    let system_code = format!("1000-SYS-{tenant}");
    let shared = Uuid::now_v7().to_string();
    let payable = Uuid::now_v7().to_string();
    seed_system(
        store.pool(),
        &tenant,
        &book,
        &shared,
        &payable,
        &system_code,
    )
    .await;

    let key = b"kolo-integration-hmac-key-000000";
    let error = store
        .record_entry(posting(&tenant, &book, &shared, &payable, "10.00", 1), key)
        .await
        .expect_err("a shared system account must not accept a posting by default");
    let message = error.to_string();
    assert!(
        message.contains("system account") && message.contains(&system_code),
        "message should name the account code: {message}"
    );

    let entries: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."JournalEntries" WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(&tenant)
    .fetch_one(store.pool())
    .await
    .expect("count");
    assert_eq!(
        entries, 0,
        "the refusal must run before anything is written"
    );

    let mut allowed = posting(&tenant, &book, &shared, &payable, "10.00", 2);
    allowed.allow_system_accounts = true;
    let entry = store
        .record_entry(allowed, key)
        .await
        .expect("opting in accepts the shared-account posting");
    assert_eq!(entry.sequence_number, 1);
    assert_eq!(entry.lines.len(), 2);
}

async fn stored_hash(pool: &sqlx::PgPool, tenant: &str, sequence: i64) -> String {
    sqlx::query_scalar::<_, String>(
        r#"SELECT "Hash" FROM finance."JournalEntries"
           WHERE "OrganisationId" = $1::uuid AND "SequenceNumber" = $2::bigint"#,
    )
    .bind(tenant)
    .bind(sequence)
    .fetch_one(pool)
    .await
    .expect("stored hash")
}

async fn seed(pool: &sqlx::PgPool, tenant: &str, book: &str, cash: &str, payable: &str) {
    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','Isolated','ISO-{book}','NGN','General','{tenant}',true,now());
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
}

async fn seed_system(
    pool: &sqlx::PgPool,
    tenant: &str,
    book: &str,
    shared: &str,
    payable: &str,
    system_code: &str,
) {
    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','Shared','SYS-{book}','NGN','General','{tenant}',true,now());
INSERT INTO finance."Accounts" ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem","AllowNegativeBalance","CreatedAt","UpdatedAt")
VALUES
 ('{shared}','{system_code}','Shared Cash','Asset','NGN',NULL,true,false,now(),now()),
 ('{payable}','2000-{book}','Payable','Liability','NGN','{tenant}',false,false,now(),now());
"#
    );
    sqlx::raw_sql(&sql)
        .execute(pool)
        .await
        .expect("seed tenant with a system account");
}
