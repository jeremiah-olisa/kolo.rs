//! Large-dataset balance benchmark (ignored by default).
//!
//! ```bash
//! KOLO_BENCH_DATABASE_URL=postgres://postgres:pg@localhost:5432/postgres \
//!   cargo test -p kolo-store-postgres --test balance_benchmark -- --ignored --nocapture
//! ```

use std::time::Instant;

use kolo_core::ports::LedgerReadStore;
use kolo_core::reads::{BalanceMode, BalanceQuery};
use kolo_core::LedgerId;
use kolo_store_postgres::PostgresStore;
use uuid::Uuid;

const ENTRIES: i64 = 50_000;

#[tokio::test]
#[ignore = "seeds 50,000 entries; run explicitly with KOLO_BENCH_DATABASE_URL"]
async fn snapshot_read_beats_full_history_on_a_large_dataset() {
    let Ok(url) = std::env::var("KOLO_BENCH_DATABASE_URL")
        .or_else(|_| std::env::var("KOLO_TEST_DATABASE_URL"))
    else {
        eprintln!("skipping: KOLO_BENCH_DATABASE_URL is not set");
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

    let query = |mode| BalanceQuery {
        organisation_id: Some(id(&tenant)),
        book_id: Some(id(&book)),
        account_id: id(&cash),
        through_sequence: Some(ENTRIES),
        mode,
    };

    let full_start = Instant::now();
    let authoritative = store
        .read_balance(query(BalanceMode::Authoritative))
        .await
        .expect("authoritative balance");
    let full = full_start.elapsed();
    assert_eq!(
        authoritative.net_debit_positive.format_f8(),
        "50000.00000000"
    );

    // Snapshot near the head: the read only sums the tail after it.
    store
        .build_balance_snapshot(Some(id(&tenant)), id(&book), id(&cash), ENTRIES - 100)
        .await
        .expect("build snapshot");

    let snapshot_start = Instant::now();
    let snapshot = store
        .read_balance(query(BalanceMode::Snapshot))
        .await
        .expect("snapshot balance");
    let fast = snapshot_start.elapsed();

    assert_eq!(
        snapshot.net_debit_positive,
        authoritative.net_debit_positive
    );
    assert_eq!(snapshot.source, kolo_core::reads::BalanceSource::Snapshot);
    assert_eq!(snapshot.delta_lines, 100);
    assert!(store
        .verify_balance_snapshot(Some(id(&tenant)), id(&book), id(&cash), ENTRIES,)
        .await
        .expect("verify snapshot"));

    eprintln!(
        "balance benchmark: authoritative={full:?} snapshot={fast:?} \
         rows={ENTRIES} snapshot_sequence={:?}",
        snapshot.snapshot_sequence
    );
    assert!(
        fast < full,
        "snapshot path was not faster: authoritative={full:?}, snapshot={fast:?}"
    );
}

fn id(text: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(text).expect("valid fixture GUID")
}

async fn seed(pool: &sqlx::PgPool, tenant: &str, book: &str, cash: &str, payable: &str) {
    sqlx::raw_sql(&format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','Bench','BENCH','NGN','General','{tenant}',true,now());
INSERT INTO finance."Accounts" ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem","AllowNegativeBalance","CreatedAt","UpdatedAt")
VALUES
 ('{cash}','1000','Cash','Asset','NGN','{tenant}',false,false,now(),now()),
 ('{payable}','2000','Payable','Liability','NGN','{tenant}',false,false,now(),now());
"#
    ))
    .execute(pool)
    .await
    .expect("seed book/accounts");

    sqlx::raw_sql("CREATE EXTENSION IF NOT EXISTS pgcrypto")
        .execute(pool)
        .await
        .expect("pgcrypto");

    // Seed-only: bypass row triggers for a bulk load. The ledger's append-only
    // and balance triggers are re-enabled by the session boundary.
    let mut tx = pool.begin().await.expect("begin seed");
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .expect("bypass triggers");
    sqlx::query(&format!(
        r#"
INSERT INTO finance."JournalEntries"
("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash",
 "SignatureVersion","IsReversal","BookId","OrganisationId","Source","CreatedByUserId","CreatedAt")
SELECT gen_random_uuid(),
       now(), 'BENCH-' || g, 'bench', g,
       CASE WHEN g = 1 THEN 'GENESIS' ELSE repeat('a', 64) END,
       repeat('a', 64), 'HMAC-SHA256-v3', false, '{book}', '{tenant}', 'API', 'u', now()
FROM generate_series(1, {ENTRIES}) AS g
"#
    ))
    .execute(&mut *tx)
    .await
    .expect("insert entries");

    sqlx::query(&format!(
        r#"
INSERT INTO finance."JournalLines"
("Id","JournalEntryId","AccountId","Amount","EntryType","Currency",
 "CreatedByUserId","BalanceBefore","BalanceAfter")
SELECT gen_random_uuid(), e."Id", '{cash}'::uuid, 1.00000000, 'Debit', 'NGN', 'u', 0, 0
FROM finance."JournalEntries" e
WHERE e."OrganisationId" = '{tenant}'::uuid AND e."BookId" = '{book}'::uuid
"#
    ))
    .execute(&mut *tx)
    .await
    .expect("insert debit lines");

    sqlx::query(&format!(
        r#"
INSERT INTO finance."JournalLines"
("Id","JournalEntryId","AccountId","Amount","EntryType","Currency",
 "CreatedByUserId","BalanceBefore","BalanceAfter")
SELECT gen_random_uuid(), e."Id", '{payable}'::uuid, 1.00000000, 'Credit', 'NGN', 'u', 0, 0
FROM finance."JournalEntries" e
WHERE e."OrganisationId" = '{tenant}'::uuid AND e."BookId" = '{book}'::uuid
"#
    ))
    .execute(&mut *tx)
    .await
    .expect("insert credit lines");
    tx.commit().await.expect("commit seed");
    sqlx::raw_sql(r#"ANALYZE finance."JournalEntries"; ANALYZE finance."JournalLines";"#)
        .execute(pool)
        .await
        .expect("analyze seed");
}
