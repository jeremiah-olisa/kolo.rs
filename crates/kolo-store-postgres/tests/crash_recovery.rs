//! Crash and connection-termination recovery tests (`T-CRASH-*`).

mod support;

use std::process::Command;

use kolo_core::ports::{JournalStore, LedgerAuditStore, StaticHashKeyProvider};
use kolo_store_postgres::PostgresStore;
use sqlx::Row;

#[tokio::test]
async fn t_crash_001_002_killed_writer_mid_entry_leaves_no_partial_rows_and_chain_continues() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    // Commit entry 1 normally.
    let e1 = store
        .record_entry(fixture.posting("CRASH-1", "25.00", 1), support::TEST_KEY)
        .await
        .expect("entry 1");
    assert_eq!(e1.sequence_number, 1);

    // T-CRASH-001: Start a writer tx, insert JournalEntries (without lines), then terminate backend.
    let crash_store = PostgresStore::connect(&url, "finance")
        .await
        .expect("crash conn");
    let mut tx = crash_store.pool().begin().await.expect("begin");
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *tx)
        .await
        .expect("pid");
    let partial_id = support::new_uuid();
    sqlx::query(
        r#"INSERT INTO finance."JournalEntries"
           ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash",
            "Hash","SignatureVersion","IsReversal","BookId","OrganisationId","CreatedByUserId","CreatedAt","Source")
           VALUES ($1::uuid,now(),'CRASH-PARTIAL','partial',2,$2,repeat('b',64),'v3',false,$3::uuid,$4::uuid,'u',now(),'api')"#,
    )
    .bind(&partial_id)
    .bind(e1.hash.as_deref().unwrap())
    .bind(&fixture.book_id)
    .bind(&fixture.tenant_id)
    .execute(&mut *tx)
    .await
    .expect("insert partial entry");

    // Terminate backend (simulates abrupt process death).
    let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1)")
        .bind(pid)
        .fetch_one(store.pool())
        .await
        .expect("terminate");
    assert!(terminated);
    drop(tx);

    // T-CRASH-002: Also verify SIGKILL on a psql client process holding an uncommitted entry insert
    // (idle in transaction so Postgres immediately detects the closed socket on SIGKILL).
    let docker_url = url.replace(":5439/", ":5432/");
    let sql = format!(
        "BEGIN; INSERT INTO finance.\"JournalEntries\" \
         (\"Id\",\"EntryDate\",\"Reference\",\"Description\",\"SequenceNumber\",\"PreviousHash\",\
          \"Hash\",\"SignatureVersion\",\"IsReversal\",\"BookId\",\"OrganisationId\",\"CreatedByUserId\",\"CreatedAt\",\"Source\") \
         VALUES ('{}',now(),'SIGKILL-PARTIAL','sigkill',2,'{}',repeat('c',64),'v3',false,'{}','{}','u',now(),'api');",
        support::new_uuid(),
        e1.hash.as_deref().unwrap(),
        fixture.book_id,
        fixture.tenant_id
    );
    let status = Command::new("docker")
        .args([
            "exec",
            "kolo-pg16",
            "sh",
            "-c",
            "{ printf '%s\\n' \"$2\"; sleep 30; } >/dev/null 2>&1 | psql \"$1\" >/dev/null 2>&1 & p=$!; sleep 0.2; kill -9 $p; wait $p 2>/dev/null || true",
            "sh",
            &docker_url,
            &sql,
        ])
        .status()
        .expect("run SIGKILL psql");
    assert!(status.success());

    // Wait briefly for Postgres to clean up the killed session if still closing.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // Verify no entry without lines exists and counts are still (1, 2, 1).
    let orphan_count: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."JournalEntries" e
           WHERE e."OrganisationId" = $1::uuid
             AND NOT EXISTS (SELECT 1 FROM finance."JournalLines" l WHERE l."JournalEntryId" = e."Id")"#,
    )
    .bind(&fixture.tenant_id)
    .fetch_one(store.pool())
    .await
    .expect("orphan check");
    assert_eq!(orphan_count, 0, "no entry without lines may exist");
    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (1, 2, 1)
    );

    // Post next entry: must get sequence 2 and pass audit_integrity.
    let e2 = store
        .record_entry(fixture.posting("CRASH-2", "15.00", 2), support::TEST_KEY)
        .await
        .expect("entry 2 after crash");
    assert_eq!(e2.sequence_number, 2);
    assert_eq!(e2.previous_hash, e1.hash.unwrap());

    let audit = store
        .audit_integrity(
            fixture.org,
            &StaticHashKeyProvider::new(Some("dev-key".to_owned()), support::TEST_KEY.to_vec()),
        )
        .await
        .expect("audit");
    assert!(audit.ok(), "audit failed after crash recovery: {audit:?}");
    assert_eq!(audit.entries_checked, 2);

    // Confirm no stray row with sequence > 2.
    let row = sqlx::query(
        r#"SELECT MAX("SequenceNumber")::bigint FROM finance."JournalEntries" WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(&fixture.tenant_id)
    .fetch_one(store.pool())
    .await
    .unwrap();
    let max_seq: i64 = row.get(0);
    assert_eq!(max_seq, 2);
}
