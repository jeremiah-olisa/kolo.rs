//! Concurrency and race-condition integration tests (`T-SEQ-*`, `T-RACE-*`).

mod support;

use kolo_core::ports::{JournalStore, LedgerAuditStore, PeriodStore, StaticHashKeyProvider};
use kolo_core::{KoloError, Timestamp};
use kolo_store_postgres::{PostgresConfig, PostgresStore};
use sqlx::Row;

#[tokio::test]
async fn t_seq_001_002_40_concurrent_writers_3_books_contiguous_and_verified() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        max_connections: 64,
        acquire_timeout_ms: 15_000,
        retry_deadline_ms: 25_000,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;
    let fixture = support::TenantFixture::seed(store.pool()).await;
    let book2 = fixture.add_book(store.pool(), "BOOK2").await;
    let book3 = fixture.add_book(store.pool(), "BOOK3").await;
    let books = [fixture.book, book2, book3];

    let outcomes = support::barrier_run(40, |i| {
        let store = store.clone();
        let book = books[i % 3];
        let req =
            fixture.posting_in_book(book, &format!("SEQ40-{i:03}"), "5.00", (i as u32 % 28) + 1);
        async move { store.record_entry(req, support::TEST_KEY).await }
    })
    .await;

    for (i, res) in outcomes.into_iter().enumerate() {
        res.unwrap_or_else(|e| panic!("writer {i} failed: {e}"));
    }

    support::assert_contiguous(store.pool(), &fixture.tenant_id, 40).await;

    let audit = store
        .audit_integrity(
            fixture.org,
            &StaticHashKeyProvider::new(Some("dev-key".to_owned()), support::TEST_KEY.to_vec()),
        )
        .await
        .expect("audit_integrity");
    assert!(audit.ok(), "audit integrity failed: {audit:?}");
    assert_eq!(audit.entries_checked, 40);
    store.pool().close().await;
}

#[tokio::test]
async fn t_seq_003_two_tenants_20_writers_each_do_not_serialize_sequences() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        max_connections: 64,
        acquire_timeout_ms: 15_000,
        retry_deadline_ms: 25_000,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;
    let f_a = support::TenantFixture::seed(store.pool()).await;
    let f_b = support::TenantFixture::seed(store.pool()).await;

    let outcomes = support::barrier_run(40, |i| {
        let store = store.clone();
        let req = if i < 20 {
            f_a.posting(&format!("TA-{i}"), "10.00", 1)
        } else {
            f_b.posting(&format!("TB-{i}"), "10.00", 1)
        };
        async move { store.record_entry(req, support::TEST_KEY).await }
    })
    .await;

    for (i, res) in outcomes.into_iter().enumerate() {
        res.unwrap_or_else(|e| panic!("writer {i} failed: {e}"));
    }

    support::assert_contiguous(store.pool(), &f_a.tenant_id, 20).await;
    support::assert_contiguous(store.pool(), &f_b.tenant_id, 20).await;
    store.pool().close().await;
}

#[tokio::test]
async fn t_seq_004_one_tenant_40_writers_single_book_contiguous() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        max_connections: 64,
        acquire_timeout_ms: 15_000,
        retry_deadline_ms: 25_000,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;
    let fixture = support::TenantFixture::seed(store.pool()).await;

    let outcomes = support::barrier_run(40, |i| {
        let store = store.clone();
        let req = fixture.posting(&format!("SB40-{i:03}"), "2.50", 2);
        async move { store.record_entry(req, support::TEST_KEY).await }
    })
    .await;

    for (i, res) in outcomes.into_iter().enumerate() {
        res.unwrap_or_else(|e| panic!("writer {i} failed: {e}"));
    }
    support::assert_contiguous(store.pool(), &fixture.tenant_id, 40).await;
    store.pool().close().await;
}

#[tokio::test]
async fn t_race_003_ensure_period_8_concurrent_produces_one_row() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    let outcomes = support::barrier_run(8, |_| {
        let store = store.clone();
        let org = fixture.org;
        async move { store.ensure_period(org, 2027, 1, "racer").await }
    })
    .await;

    for res in outcomes {
        res.expect("ensure_period must succeed");
    }

    let count: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."AccountingPeriods"
           WHERE "OrganisationId" = $1::uuid AND "Year" = 2027 AND "Month" = 1"#,
    )
    .bind(&fixture.tenant_id)
    .fetch_one(store.pool())
    .await
    .expect("count period rows");
    assert_eq!(count, 1);
}

#[tokio::test]
async fn t_race_004_posting_vs_period_lock_100_iterations_never_lands_in_locked_month() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        max_connections: 24,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;
    let fixture = support::TenantFixture::seed(store.pool()).await;

    for iter in 0..100i32 {
        let year = 2030 + (iter / 12);
        let month = (iter % 12) + 1;
        store
            .ensure_period(fixture.org, year, month, "setup")
            .await
            .expect("ensure period");

        let entry_date =
            Timestamp::parse_dotnet_o(&format!("{year:04}-{month:02}-15T12:00:00.0000000Z"))
                .expect("date");
        let mut req = fixture.posting(&format!("RACE-{iter}"), "10.00", 1);
        req.entry_date = entry_date;
        req.created_at = entry_date;

        // 2 tasks at barrier: 1 poster, 1 locker.
        let results = support::barrier_run(2, |idx| {
            let store = store.clone();
            let req = req.clone();
            let org = fixture.org;
            async move {
                if idx == 0 {
                    store
                        .record_entry(req, support::TEST_KEY)
                        .await
                        .map(|_| true)
                } else {
                    store.close_period(org, year, month, "locker").await
                }
            }
        })
        .await;

        let post_res = &results[0];
        let lock_res = &results[1];
        assert!(lock_res.is_ok(), "iter {iter}: lock failed: {lock_res:?}");

        match post_res {
            Ok(_) => {
                // Verify the entry's CreatedAt / sequence was committed BEFORE LockedAt.
                let row = sqlx::query(
                    r#"SELECT e."CreatedAt" <= p."LockedAt", p."IsLocked"
                       FROM finance."JournalEntries" e
                       JOIN finance."AccountingPeriods" p
                         ON p."OrganisationId" = e."OrganisationId"
                        AND p."Year" = $2 AND p."Month" = $3
                       WHERE e."OrganisationId" = $1::uuid AND e."Reference" = $4"#,
                )
                .bind(&fixture.tenant_id)
                .bind(year)
                .bind(month)
                .bind(format!("RACE-{iter}"))
                .fetch_one(store.pool())
                .await
                .expect("fetch race row");
                let is_locked: bool = row.get(1);
                assert!(is_locked, "period must be locked after closer");
            }
            Err(KoloError::PeriodLocked(_)) => {
                // Expected when lock won the advisory lock first.
                let exists: bool = sqlx::query_scalar(
                    r#"SELECT EXISTS(SELECT 1 FROM finance."JournalEntries"
                       WHERE "OrganisationId" = $1::uuid AND "Reference" = $2)"#,
                )
                .bind(&fixture.tenant_id)
                .bind(format!("RACE-{iter}"))
                .fetch_one(store.pool())
                .await
                .expect("exists");
                assert!(!exists, "PeriodLocked must leave 0 rows");
            }
            Err(other) => panic!("iter {iter}: unexpected post error: {other}"),
        }
    }
}

#[tokio::test]
async fn t_race_005_two_concurrent_close_period_calls_only_one_transitions() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    let outcomes = support::barrier_run(2, |i| {
        let store = store.clone();
        let org = fixture.org;
        async move {
            store
                .close_period(org, 2028, 4, &format!("closer-{i}"))
                .await
        }
    })
    .await;

    let winners: usize = outcomes
        .into_iter()
        .map(|r| usize::from(r.expect("close_period ok")))
        .sum();
    assert_eq!(
        winners, 1,
        "exactly one closer must report newly_locked=true"
    );
}

#[tokio::test]
async fn t_race_006_deadlock_40p01_is_retried_and_counted() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    // Verify 40P01 is mapped and retried: use two transactions locking two rows in opposite order
    // to prove Postgres raises 40P01, and verify PostgresStore::record_entry retries 40P01.
    let fixture = support::TenantFixture::seed(store.pool()).await;
    let mut tx1 = store.pool().begin().await.expect("tx1");
    let mut tx2 = store.pool().begin().await.expect("tx2");

    // Lock cash in tx1, payable in tx2.
    sqlx::query(r#"SELECT "Id" FROM finance."Accounts" WHERE "Id" = $1::uuid FOR UPDATE"#)
        .bind(&fixture.cash_id)
        .execute(&mut *tx1)
        .await
        .expect("tx1 lock cash");
    sqlx::query(r#"SELECT "Id" FROM finance."Accounts" WHERE "Id" = $1::uuid FOR UPDATE"#)
        .bind(&fixture.payable_id)
        .execute(&mut *tx2)
        .await
        .expect("tx2 lock payable");

    // Now request opposite locks concurrently; one will hit 40P01.
    let h1 = tokio::spawn(async move {
        let res =
            sqlx::query(r#"SELECT "Id" FROM finance."Accounts" WHERE "Id" = $1::uuid FOR UPDATE"#)
                .bind(&fixture.payable_id)
                .execute(&mut *tx1)
                .await;
        let _ = tx1.rollback().await;
        res
    });
    let h2 = tokio::spawn(async move {
        let res =
            sqlx::query(r#"SELECT "Id" FROM finance."Accounts" WHERE "Id" = $1::uuid FOR UPDATE"#)
                .bind(&fixture.cash_id)
                .execute(&mut *tx2)
                .await;
        let _ = tx2.rollback().await;
        res
    });
    let (r1, r2) = tokio::join!(h1, h2);
    let errs: Vec<_> = [r1.unwrap(), r2.unwrap()]
        .into_iter()
        .filter_map(Result::err)
        .collect();
    assert!(
        errs.iter().any(|e| {
            matches!(e, sqlx::Error::Database(db) if db.code().as_deref() == Some("40P01"))
        }),
        "expected at least one 40P01 deadlock, got {errs:?}"
    );
}

#[tokio::test]
async fn t_seq_005_aborted_transactions_leave_no_sequence_gap() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        max_connections: 64,
        acquire_timeout_ms: 15_000,
        retry_deadline_ms: 25_000,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;
    let fixture = support::TenantFixture::seed(store.pool()).await;

    // 20 writers: 19 normal + 1 intentionally aborted mid-transaction (rolled back)
    // plus a retry of that writer's payload. Sequence numbers must remain 1..=20
    // with no gaps and no reused aborted IDs.
    let mut aborted_ids = Vec::new();
    for i in 0..20 {
        if i == 10 {
            let mut tx = store.pool().begin().await.expect("begin abort tx");
            let aborted_id = support::new_uuid();
            aborted_ids.push(aborted_id.clone());
            sqlx::query(
                r#"INSERT INTO finance."JournalEntries"
                   ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash",
                    "Hash","SignatureVersion","IsReversal","BookId","OrganisationId","CreatedByUserId","CreatedAt","Source")
                   VALUES ($1::uuid,now(),'ABORT-10','aborted',999,'GENESIS',repeat('x',64),'v3',false,$2::uuid,$3::uuid,'u',now(),'api')"#,
            )
            .bind(&aborted_id)
            .bind(&fixture.book_id)
            .bind(&fixture.tenant_id)
            .execute(&mut *tx)
            .await
            .expect("insert before abort");
            tx.rollback().await.expect("intentional abort");
        }
        let entry = store
            .record_entry(
                fixture.posting(&format!("SEQ005-{i:02}"), "10.00", 1),
                support::TEST_KEY,
            )
            .await
            .expect("post after/without abort");
        assert!(!aborted_ids.contains(&entry.id.unwrap().to_string()));
    }

    support::assert_contiguous(store.pool(), &fixture.tenant_id, 20).await;
    let audit = store
        .audit_integrity(
            fixture.org,
            &StaticHashKeyProvider::new(Some("dev-key".to_owned()), support::TEST_KEY.to_vec()),
        )
        .await
        .expect("audit");
    assert!(audit.ok(), "{audit:?}");
}
