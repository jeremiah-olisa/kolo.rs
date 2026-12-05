//! PostgreSQL read-path integration test.
//!
//! Run against a disposable database that has `0001`-`0003` applied:
//!
//! ```bash
//! KOLO_TEST_DATABASE_URL=postgres://postgres:pg@localhost:5432/postgres \
//!   cargo test -p kolo-store-postgres --test reads_postgres -- --nocapture
//! ```

use kolo_core::ports::LedgerReadStore;
use kolo_core::reads::{
    BalanceMode, BalanceQuery, JournalFilter, JournalPageRequest, JournalSortField, SortDirection,
};
use kolo_core::LedgerId;
use kolo_store_postgres::PostgresStore;
use std::sync::OnceLock;

use uuid::Uuid;

static DB_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

async fn serial() -> tokio::sync::MutexGuard<'static, ()> {
    DB_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

struct Fixture {
    tenant: String,
    book: String,
    cash: String,
    payable: String,
}

fn id(value: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(value).expect("valid fixture GUID")
}

#[tokio::test]
async fn snapshot_and_authoritative_balances_agree() {
    let _guard = serial().await;
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = seed(store.pool()).await;
    let organisation = Some(id(&fixture.tenant));
    let book = Some(id(&fixture.book));
    let cash = id(&fixture.cash);

    let authoritative = store
        .read_balance(BalanceQuery {
            organisation_id: organisation,
            book_id: book,
            account_id: cash,
            through_sequence: Some(2),
            mode: BalanceMode::Authoritative,
        })
        .await
        .expect("authoritative balance");
    assert_eq!(authoritative.net_debit_positive.format_f8(), "15.00000000");
    assert_eq!(authoritative.delta_lines, 2);

    // Build the snapshot through the real path so it carries a RowHash; a
    // hand-inserted row without one is (correctly) unservable.
    store
        .build_balance_snapshot(organisation, id(&fixture.book), cash, 1)
        .await
        .expect("seed snapshot at sequence 1");

    let snapshot = store
        .read_balance(BalanceQuery {
            organisation_id: organisation,
            book_id: book,
            account_id: cash,
            through_sequence: Some(2),
            mode: BalanceMode::Snapshot,
        })
        .await
        .expect("snapshot balance");
    assert_eq!(
        snapshot.net_debit_positive,
        authoritative.net_debit_positive
    );
    assert_eq!(snapshot.snapshot_sequence, Some(1));
    assert_eq!(snapshot.delta_lines, 1);

    store
        .build_balance_snapshot(organisation, id(&fixture.book), cash, 2)
        .await
        .expect("build snapshot");

    let after = store
        .read_balance(BalanceQuery {
            organisation_id: organisation,
            book_id: book,
            account_id: cash,
            through_sequence: Some(2),
            mode: BalanceMode::Snapshot,
        })
        .await
        .expect("snapshot after upsert");
    assert_eq!(after.snapshot_sequence, Some(2));
    assert_eq!(after.delta_lines, 0);
    assert!(store
        .verify_balance_snapshot(organisation, id(&fixture.book), cash, 2)
        .await
        .expect("verify snapshot"));
}

#[tokio::test]
async fn filtered_keyset_query_returns_lines_and_count() {
    let _guard = serial().await;
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = seed(store.pool()).await;

    let page = store
        .list_journal_entries(JournalPageRequest {
            filter: JournalFilter {
                organisation_id: Some(id(&fixture.tenant)),
                book_ids: vec![id(&fixture.book)],
                sequence_from: Some(1),
                sequence_to: Some(2),
                ..JournalFilter::default()
            },
            sort: JournalSortField::SequenceNumber,
            direction: SortDirection::Descending,
            page_size: 20,
            reference_cursor: None,
        })
        .await
        .expect("list entries");

    assert_eq!(page.total_count, 2);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].sequence_number, 2);
    assert_eq!(page.items[0].lines.len(), 2);
    assert_eq!(
        page.items[1].lines[0].balance_after.format_f8(),
        "10.00000000"
    );
    assert!(page.items[0].lines[0].account_type.is_some());
}

async fn seed(pool: &sqlx::PgPool) -> Fixture {
    let fixture = Fixture {
        tenant: Uuid::now_v7().to_string(),
        book: Uuid::now_v7().to_string(),
        cash: Uuid::now_v7().to_string(),
        payable: Uuid::now_v7().to_string(),
    };
    let sql = format!(
        r#"
CREATE EXTENSION IF NOT EXISTS pgcrypto;
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','Test','TEST-{book}','NGN','General','{tenant}',true,now());
INSERT INTO finance."Accounts" ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem","AllowNegativeBalance","CreatedAt","UpdatedAt")
VALUES
 ('{cash}','1000-{book}','Cash','Asset','NGN','{tenant}',false,false,now(),now()),
 ('{payable}','2000-{book}','Payable','Liability','NGN','{tenant}',false,false,now(),now());
INSERT INTO finance."JournalEntries"
("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash","SignatureVersion","IsReversal","BookId","Source","CreatedByUserId","CreatedAt","OrganisationId")
VALUES
 (gen_random_uuid(),now()-interval '2 hours','R1','first',1,'GENESIS',repeat('a',64),'HMAC-SHA256-v3',false,'{book}','API','u1',now()-interval '1 hour','{tenant}'),
 (gen_random_uuid(),now()-interval '1 hour','R2','second',2,repeat('a',64),repeat('b',64),'HMAC-SHA256-v3',false,'{book}','API','u1',now(),'{tenant}');
INSERT INTO finance."JournalLines" ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency","Description","CreatedByUserId","BalanceBefore","BalanceAfter")
SELECT gen_random_uuid(), e."Id", '{cash}'::uuid, 10.00000000, 'Debit', 'NGN', null, 'u1', 0, 10.00000000
FROM finance."JournalEntries" e WHERE e."OrganisationId"='{tenant}'::uuid AND e."SequenceNumber"=1;
INSERT INTO finance."JournalLines" ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency","Description","CreatedByUserId","BalanceBefore","BalanceAfter")
SELECT gen_random_uuid(), e."Id", '{payable}'::uuid, 10.00000000, 'Credit', 'NGN', null, 'u1', 0, 10.00000000
FROM finance."JournalEntries" e WHERE e."OrganisationId"='{tenant}'::uuid AND e."SequenceNumber"=1;
INSERT INTO finance."JournalLines" ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency","Description","CreatedByUserId","BalanceBefore","BalanceAfter")
SELECT gen_random_uuid(), e."Id", '{cash}'::uuid, 5.00000000, 'Debit', 'NGN', null, 'u1', 10.00000000, 15.00000000
FROM finance."JournalEntries" e WHERE e."OrganisationId"='{tenant}'::uuid AND e."SequenceNumber"=2;
INSERT INTO finance."JournalLines" ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency","Description","CreatedByUserId","BalanceBefore","BalanceAfter")
SELECT gen_random_uuid(), e."Id", '{payable}'::uuid, 5.00000000, 'Credit', 'NGN', null, 'u1', 10.00000000, 15.00000000
FROM finance."JournalEntries" e WHERE e."OrganisationId"='{tenant}'::uuid AND e."SequenceNumber"=2;
"#,
        tenant = fixture.tenant,
        book = fixture.book,
        cash = fixture.cash,
        payable = fixture.payable,
    );
    sqlx::raw_sql(&sql)
        .execute(pool)
        .await
        .expect("seed fixture");
    fixture
}
