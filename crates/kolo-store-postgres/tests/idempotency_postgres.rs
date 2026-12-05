//! Idempotency and transaction-atomicity integration tests (`T-IDEM-*`, `T-ATOM-*`).

mod support;

use kolo_core::ports::{JournalStore, KoloStore, NewJournalLine, PeriodStore};
use kolo_core::{KoloError, LedgerId};
use kolo_store_postgres::PostgresStore;
use uuid::Uuid;

#[tokio::test]
async fn t_idem_001_002_identical_and_transport_only_replay_return_same_entry() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    let req = fixture.posting("IDEM-1", "42.00", 3);
    let first = store
        .record_entry(req.clone(), support::TEST_KEY)
        .await
        .expect("first post");
    let counts_before = support::entry_counts(store.pool(), &fixture.tenant_id).await;

    // T-IDEM-001: exact replay
    let replay1 = store
        .record_entry(req.clone(), support::TEST_KEY)
        .await
        .expect("exact replay");
    assert_eq!(replay1.id, first.id);
    assert_eq!(replay1.sequence_number, first.sequence_number);

    // T-IDEM-002: transport-only fields differ (request_ip, user_agent)
    let mut transport_diff = req;
    transport_diff.request_ip = Some("10.0.0.99".to_owned());
    transport_diff.user_agent = Some("other-agent/2.0".to_owned());
    let replay2 = store
        .record_entry(transport_diff, support::TEST_KEY)
        .await
        .expect("transport-only replay");
    assert_eq!(replay2.id, first.id);
    assert_eq!(replay2.sequence_number, first.sequence_number);

    let counts_after = support::entry_counts(store.pool(), &fixture.tenant_id).await;
    assert_eq!(counts_before, counts_after);
}

#[tokio::test]
async fn t_idem_003_reference_reuse_with_different_payload_returns_conflict_and_zero_writes() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    let first = store
        .record_entry(
            fixture.posting("IDEM-CONFLICT", "100.00", 3),
            support::TEST_KEY,
        )
        .await
        .expect("first");
    let counts_before = support::entry_counts(store.pool(), &fixture.tenant_id).await;

    let err = store
        .record_entry(
            fixture.posting("IDEM-CONFLICT", "250.00", 3),
            support::TEST_KEY,
        )
        .await
        .expect_err("payload mismatch must conflict");
    assert!(
        matches!(err, KoloError::Conflict(_)),
        "expected Conflict, got {err:?}"
    );

    let counts_after = support::entry_counts(store.pool(), &fixture.tenant_id).await;
    assert_eq!(counts_before, counts_after);
    assert_eq!(first.sequence_number, 1);
}

#[tokio::test]
async fn t_idem_004_8_way_concurrent_identical_replay_produces_one_row() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;
    let req = fixture.posting("IDEM-8WAY", "15.00", 4);

    let outcomes = support::barrier_run(8, |_| {
        let store = store.clone();
        let req = req.clone();
        async move { store.record_entry(req, support::TEST_KEY).await }
    })
    .await;

    let entries: Vec<_> = outcomes
        .into_iter()
        .map(|r| r.expect("all 8 callers must succeed"))
        .collect();
    let winner_id = entries[0].id;
    for entry in &entries {
        assert_eq!(entry.id, winner_id);
        assert_eq!(entry.sequence_number, 1);
    }
    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (1, 2, 1)
    );
}

#[tokio::test]
async fn t_idem_005_8_way_concurrent_two_payload_variants() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;
    let req_a = fixture.posting("IDEM-SPLIT", "10.00", 4);
    let req_b = fixture.posting("IDEM-SPLIT", "20.00", 4);

    let outcomes = support::barrier_run(8, |i| {
        let store = store.clone();
        let req = if i % 2 == 0 {
            req_a.clone()
        } else {
            req_b.clone()
        };
        async move { (i % 2, store.record_entry(req, support::TEST_KEY).await) }
    })
    .await;

    let mut winner_variant = None;
    let mut winner_id = None;
    for (variant, res) in outcomes {
        match res {
            Ok(entry) => {
                if let Some(wv) = winner_variant {
                    assert_eq!(wv, variant, "different variant must not succeed");
                    assert_eq!(winner_id, entry.id);
                } else {
                    winner_variant = Some(variant);
                    winner_id = entry.id;
                }
            }
            Err(KoloError::Conflict(_)) => {}
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    assert!(winner_id.is_some());
    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (1, 2, 1)
    );
}

#[tokio::test]
async fn t_idem_012_013_duplicate_account_and_book_return_conflict_not_500() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    // T-IDEM-012: duplicate account code 1000
    let acc_err = store
        .create_account(kolo_core::records::NewAccount {
            id: LedgerId::parse_dotnet_str(&Uuid::now_v7().to_string()).unwrap(),
            organisation_id: fixture.org,
            code: "1000".to_owned(),
            name: "Duplicate Cash".to_owned(),
            account_type: kolo_core::records::AccountType::Asset,
            currency: "NGN".to_owned(),
            parent_account_id: None,
            metadata_json: None,
            allow_negative_balance: false,
            allow_contra_normal_posting: false,
            minimum_balance: None,
            maximum_balance: None,
            minimum_transaction_amount: None,
            maximum_transaction_amount: None,
            allowed_posting_sides: kolo_core::records::AccountPostingSides::Both,
            created_by_user_id: Some("tester".to_owned()),
        })
        .await
        .expect_err("duplicate account must fail");
    assert!(
        matches!(acc_err, KoloError::Conflict(_)),
        "expected Conflict, got {acc_err:?}"
    );

    // T-IDEM-013: duplicate book code MAIN
    let book_err = store
        .create_book(
            fixture.org,
            "MAIN".to_owned(),
            "Dup Book".to_owned(),
            "NGN".to_owned(),
            "tester",
        )
        .await
        .expect_err("duplicate book must fail");
    assert!(
        matches!(book_err, KoloError::Conflict(_)),
        "expected Conflict, got {book_err:?}"
    );
}

#[tokio::test]
async fn t_idem_015_016_lock_and_unlock_period_idempotent() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    assert!(store
        .set_period_locked(fixture.org, 2029, 2, true, "actor1")
        .await
        .unwrap());
    let locked_at_1: Option<String> = sqlx::query_scalar(
        r#"SELECT "LockedAt"::text FROM finance."AccountingPeriods"
           WHERE "OrganisationId" = $1::uuid AND "Year" = 2029 AND "Month" = 2"#,
    )
    .bind(&fixture.tenant_id)
    .fetch_one(store.pool())
    .await
    .unwrap();

    assert!(!store
        .set_period_locked(fixture.org, 2029, 2, true, "actor2")
        .await
        .unwrap());
    let locked_at_2: Option<String> = sqlx::query_scalar(
        r#"SELECT "LockedAt"::text FROM finance."AccountingPeriods"
           WHERE "OrganisationId" = $1::uuid AND "Year" = 2029 AND "Month" = 2"#,
    )
    .bind(&fixture.tenant_id)
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(
        locked_at_1, locked_at_2,
        "LockedAt must only transition once"
    );

    assert!(store
        .set_period_locked(fixture.org, 2029, 2, false, "actor1")
        .await
        .unwrap());
    assert!(store
        .set_period_locked(fixture.org, 2029, 2, false, "actor1")
        .await
        .unwrap());
    assert!(!store.is_period_locked(fixture.org, 2029, 2).await.unwrap());
}

#[tokio::test]
async fn t_atom_001_002_failure_mid_entry_leaves_zero_rows() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    // T-ATOM-001: third line references a non-existent account -> rollback all.
    let mut bad = fixture.posting("ATOM-1", "10.00", 5);
    let missing = support::id(&support::new_uuid());
    bad.lines = vec![
        NewJournalLine {
            account_id: fixture.cash,
            is_debit: true,
            amount: support::money("10.00"),
            currency: "NGN".to_owned(),
            description: None,
            metadata_json: None,
        },
        NewJournalLine {
            account_id: fixture.payable,
            is_debit: false,
            amount: support::money("5.00"),
            currency: "NGN".to_owned(),
            description: None,
            metadata_json: None,
        },
        NewJournalLine {
            account_id: missing,
            is_debit: false,
            amount: support::money("5.00"),
            currency: "NGN".to_owned(),
            description: None,
            metadata_json: None,
        },
    ];
    let err = store
        .record_entry(bad, support::TEST_KEY)
        .await
        .expect_err("missing account");
    assert!(matches!(err, KoloError::NotFound(_)));
    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (0, 0, 0)
    );

    // T-ATOM-002: balance guard fails on line 2 (set AllowNegativeBalance=false, AllowContraNormalPosting=false on cash, try credit).
    sqlx::query(
        r#"UPDATE finance."Accounts"
           SET "AllowNegativeBalance" = false, "AllowContraNormalPosting" = false
           WHERE "Id" = $1::uuid"#,
    )
    .bind(&fixture.cash_id)
    .execute(store.pool())
    .await
    .unwrap();
    let mut neg = fixture.posting("ATOM-2", "10.00", 5);
    neg.lines[0].is_debit = false;
    neg.lines[1].is_debit = true;
    let err2 = store
        .record_entry(neg, support::TEST_KEY)
        .await
        .expect_err("negative balance");
    assert!(matches!(err2, KoloError::Validation(_)));
    assert_eq!(
        support::entry_counts(store.pool(), &fixture.tenant_id).await,
        (0, 0, 0)
    );
}

#[tokio::test]
async fn t_atom_003_period_lock_between_guard_and_insert_never_partial() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");

    // Race record_entry against set_period_locked across multiple trials to exercise
    // both commit-before-lock and PeriodLocked outcomes without ever leaving partial rows.
    for trial in 0..10 {
        let fixture = support::TenantFixture::seed(store.pool()).await;
        let req = fixture.posting(&format!("ATOM3-{trial:02}"), "10.00", 5);
        let org = fixture.org;

        let s1 = store.clone();
        let s2 = store.clone();
        let (post_res, lock_res) = tokio::join!(
            async move { s1.record_entry(req, support::TEST_KEY).await },
            async move { s2.set_period_locked(org, 2026, 6, true, "locker").await },
        );

        lock_res.expect("set_period_locked must succeed");
        match post_res {
            Ok(entry) => {
                assert_eq!(entry.sequence_number, 1);
                assert_eq!(
                    support::entry_counts(store.pool(), &fixture.tenant_id).await,
                    (1, 2, 1),
                    "committed entry must have 1 entry, 2 lines, seq 1"
                );
            }
            Err(KoloError::PeriodLocked(_)) => {
                assert_eq!(
                    support::entry_counts(store.pool(), &fixture.tenant_id).await,
                    (0, 0, 0),
                    "PeriodLocked must leave 0 partial rows and unchanged sequence"
                );
            }
            Err(other) => panic!("unexpected error on trial {trial}: {other}"),
        }
        assert!(store.is_period_locked(fixture.org, 2026, 6).await.unwrap());
    }
}

#[tokio::test]
async fn t_s16_b04_reversal_uniqueness_is_not_retried() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = support::TenantFixture::seed(store.pool()).await;

    let original = store
        .record_entry(fixture.posting("S16-ORIG", "10.00", 5), support::TEST_KEY)
        .await
        .expect("original");

    let mut first = fixture.posting("S16-REV-1", "10.00", 6);
    first.is_reversal = true;
    first.reversed_entry_id = original.id;
    first.reversal_reason = Some("posted in error".to_owned());
    store
        .record_entry(first.clone(), support::TEST_KEY)
        .await
        .expect("first reversal");

    let mut second = first;
    second.reference = "S16-REV-2".to_owned();
    let retries_before = store.metrics().retries();
    let error = store
        .record_entry(second, support::TEST_KEY)
        .await
        .expect_err("a second reversal of the same entry must fail");
    assert!(
        matches!(&error, KoloError::Conflict(message) if message == "reversal conflict"),
        "{error:?}"
    );
    assert_eq!(
        store.metrics().retries(),
        retries_before,
        "an impossible reversal must not consume the retry budget"
    );
}
