//! Timeout, cancellation, and pool exhaustion integration tests (`T-TMO-*`).

mod support;

use std::time::Duration;

use kolo_core::ports::{JournalStore, KoloStore};
use kolo_core::KoloError;
use kolo_store_postgres::{PostgresConfig, PostgresStore};

#[tokio::test]
async fn t_tmo_001_lock_timeout_maps_to_timeout_and_leaves_zero_rows() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        lock_timeout_ms: 100,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;
    let fixture = support::TenantFixture::seed(store.pool()).await;

    // Hold exclusive advisory lock on the period key (2026, 6) from a separate connection.
    let admin = PostgresStore::connect(&url, "finance")
        .await
        .expect("admin");
    let mut blocker_tx = admin.pool().begin().await.expect("blocker tx");
    let lock_key = format!("{}:2026:6", fixture.tenant_id);
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(&lock_key)
        .execute(&mut *blocker_tx)
        .await
        .expect("acquire exclusive lock");

    let err = store
        .record_entry(fixture.posting("TMO-LOCK", "10.00", 1), support::TEST_KEY)
        .await
        .expect_err("lock_timeout must fire");
    assert!(
        matches!(err, KoloError::Timeout(_)),
        "expected Timeout, got {err:?}"
    );
    assert!(store.metrics().timeouts() >= 1);
    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (0, 0, 0)
    );

    blocker_tx.rollback().await.expect("release lock");

    // Connection must remain reusable after timeout.
    let ok = store
        .record_entry(
            fixture.posting("TMO-LOCK-OK", "10.00", 1),
            support::TEST_KEY,
        )
        .await
        .expect("subsequent post must succeed");
    assert_eq!(ok.sequence_number, 1);
}

#[tokio::test]
async fn t_tmo_002_statement_timeout_maps_to_timeout() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        statement_timeout_ms: 50,
        lock_timeout_ms: 5_000,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;
    let fixture = support::TenantFixture::seed(store.pool()).await;

    // Hold FOR UPDATE on the account row so update_account hits statement_timeout (57014)
    // before lock_timeout (5000ms).
    let admin = PostgresStore::connect(&url, "finance")
        .await
        .expect("admin");
    let mut blocker_tx = admin.pool().begin().await.expect("blocker tx");
    sqlx::query(r#"SELECT "Id" FROM finance."Accounts" WHERE "Id" = $1::uuid FOR UPDATE"#)
        .bind(&fixture.cash_id)
        .execute(&mut *blocker_tx)
        .await
        .expect("lock account row");

    let err = store
        .update_account(
            fixture.cash,
            fixture.org,
            Some("New Cash".to_owned()),
            None,
            None,
            None,
            None,
            false,
            None,
        )
        .await
        .expect_err("statement_timeout must fire");
    assert!(
        matches!(err, KoloError::Timeout(_)),
        "expected Timeout, got {err:?}"
    );
    assert!(store.metrics().timeouts() >= 1);
    blocker_tx.rollback().await.expect("release lock");
}

#[tokio::test]
async fn t_tmo_003_acquire_timeout_maps_to_timeout_without_hanging() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let admin = PostgresStore::connect(&url, "finance")
        .await
        .expect("admin");
    let fixture = support::TenantFixture::seed(admin.pool()).await;

    let cfg = PostgresConfig {
        max_connections: 1,
        acquire_timeout_ms: 200,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;

    // Hold the single connection in the pool.
    let held = store.pool().acquire().await.expect("acquire sole conn");
    let err = store
        .record_entry(fixture.posting("TMO-ACQ", "10.00", 1), support::TEST_KEY)
        .await
        .expect_err("acquire_timeout must fire");
    assert!(
        matches!(err, KoloError::Timeout(_)),
        "expected Timeout, got {err:?}"
    );
    assert!(store.metrics().timeouts() >= 1);
    drop(held);
}

#[tokio::test]
async fn t_tmo_004_timeout_after_entry_insert_rolls_back_completely() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    let mut tx = store.pool().begin().await.expect("tx");
    sqlx::query("SET LOCAL statement_timeout = '50ms'")
        .execute(&mut *tx)
        .await
        .expect("set timeout");
    let entry_id = support::new_uuid();
    sqlx::query(
        r#"INSERT INTO finance."JournalEntries"
           ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash",
            "Hash","SignatureVersion","IsReversal","BookId","OrganisationId","CreatedByUserId","CreatedAt","Source")
           VALUES ($1::uuid,now(),'TMO-ROLLBACK','desc',1,'GENESIS',repeat('a',64),'v3',false,$2::uuid,$3::uuid,'u',now(),'api')"#,
    )
    .bind(&entry_id)
    .bind(&fixture.book_id)
    .bind(&fixture.tenant_id)
    .execute(&mut *tx)
    .await
    .expect("insert entry");

    let err = sqlx::query("SELECT pg_sleep(0.2)")
        .execute(&mut *tx)
        .await
        .expect_err("timeout after insert");
    assert!(matches!(err, sqlx::Error::Database(ref db) if db.code().as_deref() == Some("57014")));
    tx.rollback().await.expect("rollback");

    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (0, 0, 0)
    );
}

#[tokio::test]
async fn t_tmo_005_injected_40001_retried_three_times_and_counted() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    // Clean up any leftover objects from an earlier interrupted run before creating.
    sqlx::query(r#"DROP TRIGGER IF EXISTS _tmo005_trigger ON finance."JournalEntries""#)
        .execute(store.pool())
        .await
        .expect("drop trigger if exists");
    sqlx::query("DROP FUNCTION IF EXISTS finance._tmo005_fail3()")
        .execute(store.pool())
        .await
        .expect("drop function if exists");
    sqlx::query("DROP SEQUENCE IF EXISTS finance._tmo005_seq")
        .execute(store.pool())
        .await
        .expect("drop sequence if exists");

    sqlx::query("CREATE SEQUENCE finance._tmo005_seq")
        .execute(store.pool())
        .await
        .expect("create seq");
    sqlx::query(
        r#"CREATE FUNCTION finance._tmo005_fail3() RETURNS trigger AS $$
        BEGIN
            IF NEW."Reference" = 'TMO-005-RETRY' AND nextval('finance._tmo005_seq') <= 3 THEN
                RAISE EXCEPTION 'injected serialization failure' USING ERRCODE = '40001';
            END IF;
            RETURN NEW;
        END;
        $$ LANGUAGE plpgsql"#,
    )
    .execute(store.pool())
    .await
    .expect("create trigger function");
    sqlx::query(
        r#"CREATE TRIGGER _tmo005_trigger
           BEFORE INSERT ON finance."JournalEntries"
           FOR EACH ROW
           EXECUTE FUNCTION finance._tmo005_fail3()"#,
    )
    .execute(store.pool())
    .await
    .expect("create trigger");

    let res = store
        .record_entry(
            fixture.posting("TMO-005-RETRY", "10.00", 1),
            support::TEST_KEY,
        )
        .await;

    // Always clean up trigger/function/sequence before asserting so panics don't leave them behind.
    sqlx::query(r#"DROP TRIGGER IF EXISTS _tmo005_trigger ON finance."JournalEntries""#)
        .execute(store.pool())
        .await
        .expect("cleanup trigger");
    sqlx::query("DROP FUNCTION IF EXISTS finance._tmo005_fail3()")
        .execute(store.pool())
        .await
        .expect("cleanup function");
    sqlx::query("DROP SEQUENCE IF EXISTS finance._tmo005_seq")
        .execute(store.pool())
        .await
        .expect("cleanup sequence");

    let entry = res.expect("record_entry must succeed after 3 retries");
    assert_eq!(entry.sequence_number, 1);
    assert_eq!(store.metrics().retries(), 3);
    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (1, 2, 1)
    );
}

#[tokio::test]
async fn t_tmo_006_cancelled_posting_future_rolls_back_with_no_sequence_gap() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    // Hold exclusive lock so the posting waits inside its transaction.
    let admin = PostgresStore::connect(&url, "finance")
        .await
        .expect("admin");
    let mut blocker_tx = admin.pool().begin().await.expect("blocker tx");
    let lock_key = format!("{}:2026:6", fixture.tenant_id);
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(&lock_key)
        .execute(&mut *blocker_tx)
        .await
        .expect("lock");

    let req = fixture.posting("CANCELLED-1", "10.00", 1);
    let post_store = store.clone();
    let handle = tokio::spawn(async move { post_store.record_entry(req, support::TEST_KEY).await });

    // Give the task a moment to enter lock wait, then abort/drop its future.
    tokio::time::sleep(Duration::from_millis(50)).await;
    handle.abort();
    let _ = handle.await;

    blocker_tx.rollback().await.expect("release lock");
    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (0, 0, 0)
    );

    let next = store
        .record_entry(
            fixture.posting("AFTER-CANCEL", "10.00", 1),
            support::TEST_KEY,
        )
        .await
        .expect("next post must succeed");
    assert_eq!(next.sequence_number, 1);
}

#[tokio::test]
async fn t_tmo_007_pool_exhaustion_queues_times_out_and_does_not_leak() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let admin = PostgresStore::connect(&url, "finance")
        .await
        .expect("admin");
    let fixture = support::TenantFixture::seed(admin.pool()).await;

    let cfg = PostgresConfig {
        max_connections: 2,
        acquire_timeout_ms: 200,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;

    // Deterministic pool exhaustion: two holders take both connections and
    // keep them until the four waiters have timed out. A time-based hold can
    // let a late-scheduled waiter acquire a released connection, so the hold
    // is released by a barrier, never by a sleep.
    let held = std::sync::Arc::new(tokio::sync::Barrier::new(3));
    let release = std::sync::Arc::new(tokio::sync::Barrier::new(3));

    let mut holders = Vec::new();
    for _ in 0..2 {
        let store = store.clone();
        let held = held.clone();
        let release = release.clone();
        holders.push(tokio::spawn(async move {
            // The pool is lazy and the request-path timeout is 200 ms, so the
            // first acquire can exceed it while the connection is opened. The
            // holder retries until it has a connection; only the waiters are
            // supposed to observe the timeout.
            let conn = tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    match store.pool().acquire().await {
                        Ok(conn) => break conn,
                        Err(sqlx::Error::PoolTimedOut) => continue,
                        Err(error) => panic!("holder acquire failed: {error}"),
                    }
                }
            })
            .await
            .expect("a holder must acquire a connection within 10s");
            held.wait().await;
            release.wait().await;
            drop(conn);
        }));
    }
    held.wait().await;

    let mut waiters = Vec::new();
    for _ in 0..4 {
        let store = store.clone();
        waiters.push(tokio::spawn(async move { store.pool().acquire().await }));
    }
    for waiter in waiters {
        let outcome = waiter.await.expect("waiter joins");
        assert!(
            matches!(outcome, Err(sqlx::Error::PoolTimedOut)),
            "every waiter must time out while both connections are held"
        );
    }

    release.wait().await;
    for holder in holders {
        holder.await.expect("holder joins");
    }

    // Verify no connection was leaked: a normal write succeeds immediately.
    let entry = store
        .record_entry(fixture.posting("NO-LEAK", "5.00", 1), support::TEST_KEY)
        .await
        .expect("pool must not leak");
    assert_eq!(entry.sequence_number, 1);
}
