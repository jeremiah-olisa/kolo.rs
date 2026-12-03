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

const ORG: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
const BOOK: &str = "11111111-1111-1111-1111-111111111111";
const CASH: &str = "22222222-2222-2222-2222-222222222222";

fn id(value: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(value).expect("valid fixture GUID")
}

#[tokio::test]
async fn snapshot_and_authoritative_balances_agree() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    seed(store.pool()).await;

    let authoritative = store
        .read_balance(BalanceQuery {
            organisation_id: Some(id(ORG)),
            book_id: Some(id(BOOK)),
            account_id: id(CASH),
            through_sequence: Some(2),
            mode: BalanceMode::Authoritative,
        })
        .await
        .expect("authoritative balance");
    assert_eq!(authoritative.net_debit_positive.format_f8(), "15.00000000");
    assert_eq!(authoritative.delta_lines, 2);

    let snapshot = store
        .read_balance(BalanceQuery {
            organisation_id: Some(id(ORG)),
            book_id: Some(id(BOOK)),
            account_id: id(CASH),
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
        .build_balance_snapshot(Some(id(ORG)), id(BOOK), id(CASH), 2)
        .await
        .expect("build snapshot");

    let after = store
        .read_balance(BalanceQuery {
            organisation_id: Some(id(ORG)),
            book_id: Some(id(BOOK)),
            account_id: id(CASH),
            through_sequence: Some(2),
            mode: BalanceMode::Snapshot,
        })
        .await
        .expect("snapshot after upsert");
    assert_eq!(after.snapshot_sequence, Some(2));
    assert_eq!(after.delta_lines, 0);
}

#[tokio::test]
async fn filtered_keyset_query_returns_lines_and_count() {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    seed(store.pool()).await;

    let page = store
        .list_journal_entries(JournalPageRequest {
            filter: JournalFilter {
                organisation_id: Some(id(ORG)),
                book_ids: vec![id(BOOK)],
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
}

async fn seed(pool: &sqlx::PgPool) {
    let sql = r#"
DELETE FROM finance."BalanceSnapshots"
WHERE "OrganisationId" = 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'
  AND "AccountId" = '22222222-2222-2222-2222-222222222222';
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('11111111-1111-1111-1111-111111111111','Test','TEST','NGN','General','aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',true,now())
ON CONFLICT ("Id") DO NOTHING;
INSERT INTO finance."Accounts" ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem","AllowNegativeBalance","CreatedAt","UpdatedAt")
VALUES
 ('22222222-2222-2222-2222-222222222222','1000','Cash','Asset','NGN','aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',false,false,now(),now()),
 ('33333333-3333-3333-3333-333333333333','2000','Payable','Liability','NGN','aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',false,false,now(),now())
ON CONFLICT ("Id") DO NOTHING;
INSERT INTO finance."JournalEntries"
("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash","SignatureVersion","IsReversal","BookId","Source","CreatedByUserId","CreatedAt","OrganisationId")
VALUES
 ('44444444-4444-4444-4444-444444444444',now()-interval '2 hours','R1','first',1,'GENESIS',repeat('a',64),'HMAC-SHA256-v3',false,'11111111-1111-1111-1111-111111111111','API','u1',now()-interval '1 hour','aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'),
 ('55555555-5555-5555-5555-555555555555',now()-interval '1 hour','R2','second',2,repeat('a',64),repeat('b',64),'HMAC-SHA256-v3',false,'11111111-1111-1111-1111-111111111111','API','u1',now(),'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa')
ON CONFLICT ("Id") DO NOTHING;
INSERT INTO finance."JournalLines" ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency","Description","CreatedByUserId","BalanceBefore","BalanceAfter")
VALUES
 ('66666666-6666-6666-6666-666666666661','44444444-4444-4444-4444-444444444444','22222222-2222-2222-2222-222222222222',10.00000000,'Debit','NGN',null,'u1',0.00000000,10.00000000),
 ('66666666-6666-6666-6666-666666666662','44444444-4444-4444-4444-444444444444','33333333-3333-3333-3333-333333333333',10.00000000,'Credit','NGN',null,'u1',0.00000000,-10.00000000),
 ('66666666-6666-6666-6666-666666666663','55555555-5555-5555-5555-555555555555','22222222-2222-2222-2222-222222222222',5.00000000,'Debit','NGN',null,'u1',10.00000000,15.00000000),
 ('66666666-6666-6666-6666-666666666664','55555555-5555-5555-5555-555555555555','33333333-3333-3333-3333-333333333333',5.00000000,'Credit','NGN',null,'u1',-10.00000000,-15.00000000)
ON CONFLICT ("Id") DO NOTHING;
INSERT INTO finance."BalanceSnapshots" ("OrganisationId","BookId","AccountId","ThroughSequenceNumber","NetDebitPositive","ChainHash")
VALUES ('aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa','11111111-1111-1111-1111-111111111111','22222222-2222-2222-2222-222222222222',1,10.00000000,repeat('a',64))
ON CONFLICT DO NOTHING;
"#;
    sqlx::raw_sql(sql)
        .execute(pool)
        .await
        .expect("seed fixture");
}
