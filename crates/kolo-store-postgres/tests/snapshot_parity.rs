//! Snapshot vs authoritative balance parity integration tests
//! (`T-SNAP-001..003`, `T-SNAP-011..015`).

mod support;

use kolo_core::ports::{JournalStore, LedgerReadStore};
use kolo_core::reads::{
    BalanceMode, BalanceQuery, BalanceSource, JournalFilter, JournalPageRequest, JournalSortField,
    SnapshotScanRequest, SortDirection,
};
use kolo_core::{LedgerId, Timestamp};
use kolo_store_postgres::PostgresStore;

#[tokio::test]
async fn t_snap_001_to_003_snapshot_and_authoritative_parity_across_reconnect() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant = support::TenantFixture::seed(store.pool()).await;

    // Seed 150 entries before building the snapshot.
    for i in 1..=150u32 {
        let amount = format!("{}.{:02}", (i % 97) + 1, i % 100);
        let day = ((i - 1) % 28) + 1;
        store
            .record_entry(
                tenant.posting(&format!("SNAP-PRE-{i:03}"), &amount, day),
                support::TEST_KEY,
            )
            .await
            .expect("seed pre-snapshot entry");
    }

    // Build snapshots at sequence 150 for both cash and payable.
    store
        .build_balance_snapshot(tenant.org, tenant.book, tenant.cash, 150)
        .await
        .expect("build cash snapshot at 150");
    store
        .build_balance_snapshot(tenant.org, tenant.book, tenant.payable, 150)
        .await
        .expect("build payable snapshot at 150");

    assert!(store
        .verify_balance_snapshot(tenant.org, tenant.book, tenant.cash, 150)
        .await
        .expect("verify cash snapshot at 150"));

    // Post 50 more entries so the snapshot at 150 is behind the tail (sequence 200).
    for i in 151..=200u32 {
        let amount = format!("{}.{:02}", (i % 53) + 1, (i * 7) % 100);
        let day = ((i - 1) % 28) + 1;
        store
            .record_entry(
                tenant.posting(&format!("SNAP-POST-{i:03}"), &amount, day),
                support::TEST_KEY,
            )
            .await
            .expect("seed post-snapshot entry");
    }

    // Verify exact parity at snapshot (150), mid-delta (175), and tail (200 / None)
    // on both the original store and a freshly reconnected PostgresStore.
    let reconnected = PostgresStore::connect(&url, "finance")
        .await
        .expect("reconnect fresh PostgresStore");

    for (client_label, client) in [("original", &store), ("reconnected", &reconnected)] {
        for account in [tenant.cash, tenant.payable] {
            for (through, expected_delta_lines) in [(Some(150), 0), (Some(175), 25), (None, 50)] {
                let auth = client
                    .read_balance(BalanceQuery {
                        organisation_id: tenant.org,
                        book_id: Some(tenant.book),
                        account_id: account,
                        through_sequence: through,
                        mode: BalanceMode::Authoritative,
                    })
                    .await
                    .expect("authoritative read");

                let snap = client
                    .read_balance(BalanceQuery {
                        organisation_id: tenant.org,
                        book_id: Some(tenant.book),
                        account_id: account,
                        through_sequence: through,
                        mode: BalanceMode::Snapshot,
                    })
                    .await
                    .expect("snapshot read");

                assert_eq!(
                    snap.net_debit_positive, auth.net_debit_positive,
                    "{client_label}: net_debit_positive mismatch at {through:?}"
                );
                assert_eq!(
                    snap.natural_balance, auth.natural_balance,
                    "{client_label}: natural_balance mismatch at {through:?}"
                );
                assert_eq!(
                    snap.snapshot_sequence,
                    Some(150),
                    "{client_label}: expected snapshot_sequence 150 at {through:?}"
                );
                assert_eq!(
                    snap.delta_lines, expected_delta_lines,
                    "{client_label}: expected {expected_delta_lines} delta lines at {through:?}"
                );
            }
        }

        assert!(client
            .verify_balance_snapshot(tenant.org, tenant.book, tenant.cash, 200)
            .await
            .expect("verify snapshot at 200"));
        assert!(client
            .verify_balance_snapshot(tenant.org, tenant.book, tenant.payable, 200)
            .await
            .expect("verify payable snapshot at 200"));
    }
}

fn amount(index: u32) -> String {
    format!("{}.{:02}", (index % 97) + 1, index % 100)
}

fn day(index: u32) -> u32 {
    ((index - 1) % 28) + 1
}

async fn seed_postings(
    store: &PostgresStore,
    tenant: &support::TenantFixture,
    book: LedgerId,
    prefix: &str,
    from: u32,
    to: u32,
) {
    for index in from..=to {
        store
            .record_entry(
                tenant.posting_in_book(
                    book,
                    &format!("{prefix}-{index:05}"),
                    &amount(index),
                    day(index),
                ),
                support::TEST_KEY,
            )
            .await
            .expect("seed posting");
    }
}

/// Build a snapshot at `through`, then assert stored == authoritative ==
/// snapshot-read on the same prefix.
async fn assert_snapshot_equals_full(
    store: &PostgresStore,
    organisation_id: Option<LedgerId>,
    book_id: LedgerId,
    account_id: LedgerId,
    through: i64,
    label: &str,
) {
    let built = store
        .build_balance_snapshot(organisation_id, book_id, account_id, through)
        .await
        .expect("build snapshot");
    let query = |mode| BalanceQuery {
        organisation_id,
        book_id: Some(book_id),
        account_id,
        through_sequence: Some(through),
        mode,
    };
    let authoritative = store
        .read_balance(query(BalanceMode::Authoritative))
        .await
        .expect("authoritative read");
    assert_eq!(
        built.net_debit_positive.format_f8(),
        authoritative.net_debit_positive.format_f8(),
        "{label}: stored snapshot must equal the full recompute"
    );

    let snapshot = store
        .read_balance(query(BalanceMode::Snapshot))
        .await
        .expect("snapshot read");
    assert_eq!(
        snapshot.net_debit_positive.format_f8(),
        authoritative.net_debit_positive.format_f8(),
        "{label}: snapshot read must equal the full recompute"
    );
    assert_eq!(
        snapshot.snapshot_sequence,
        Some(through),
        "{label}: the exact prefix snapshot must be served"
    );
    assert_eq!(snapshot.delta_lines, 0, "{label}: no delta at the prefix");
}

#[tokio::test]
async fn t_snap_011_small_parity_across_books_tenants_reversals_and_closing() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant_a = support::TenantFixture::seed(store.pool()).await;
    let tenant_b = support::TenantFixture::seed(store.pool()).await;
    let book_b = tenant_a.add_book(store.pool(), "SNAP-BOOK-B").await;

    let mut reversal_target = None;
    for index in 1..=40u32 {
        let book = if index % 2 == 0 {
            tenant_a.book
        } else {
            book_b
        };
        let entry = store
            .record_entry(
                tenant_a.posting_in_book(
                    book,
                    &format!("SMALL-A-{index:03}"),
                    &amount(index),
                    day(index),
                ),
                support::TEST_KEY,
            )
            .await
            .expect("seed tenant A");
        if reversal_target.is_none() {
            reversal_target = entry.id;
        }
    }
    for index in 1..=10u32 {
        store
            .record_entry(
                tenant_b.posting(&format!("SMALL-B-{index:03}"), &amount(index), day(index)),
                support::TEST_KEY,
            )
            .await
            .expect("seed tenant B");
    }

    let mut reversal = tenant_a.posting_in_book(book_b, "SMALL-REVERSAL", "5.00", day(3));
    reversal.is_reversal = true;
    reversal.reversed_entry_id = reversal_target;
    reversal.reversal_reason = Some("parity reversal".to_owned());
    for line in &mut reversal.lines {
        line.is_debit = !line.is_debit;
    }
    store
        .record_entry(reversal, support::TEST_KEY)
        .await
        .expect("post reversal");

    let mut closing = tenant_a.posting_in_book(book_b, "SMALL-CLOSING", "3.00", day(28));
    closing.source = "closing".to_owned();
    store
        .record_entry(closing, support::TEST_KEY)
        .await
        .expect("post closing entry");

    let head_a = store
        .next_sequence_number(tenant_a.org)
        .await
        .expect("head A")
        - 1;
    for account in [tenant_a.cash, tenant_a.payable] {
        for book in [tenant_a.book, book_b] {
            assert_snapshot_equals_full(
                &store,
                tenant_a.org,
                book,
                account,
                head_a,
                "tenant A multi-book",
            )
            .await;
        }
    }

    let head_b = store
        .next_sequence_number(tenant_b.org)
        .await
        .expect("head B")
        - 1;
    assert_snapshot_equals_full(
        &store,
        tenant_b.org,
        tenant_b.book,
        tenant_b.cash,
        head_b,
        "tenant B",
    )
    .await;

    let report = store
        .verify_snapshots(SnapshotScanRequest {
            organisation_id: tenant_a.org,
            book_id: None,
            account_id: None,
            through_sequence: None,
            sample_size: Some(100),
        })
        .await
        .expect("verify tenant A snapshots");
    assert_eq!(report.checked, 4, "tenant A stores four prefixes");
    assert!(report.ok, "unexpected drift: {:?}", report.drift);

    let report_b = store
        .verify_snapshots(SnapshotScanRequest {
            organisation_id: tenant_b.org,
            book_id: None,
            account_id: None,
            through_sequence: None,
            sample_size: Some(100),
        })
        .await
        .expect("verify tenant B snapshots");
    assert_eq!(report_b.checked, 1, "tenant B stores one prefix");
    assert!(report_b.ok, "unexpected drift: {:?}", report_b.drift);
}

#[tokio::test]
#[ignore = "seeds 10,000 postings; run explicitly with KOLO_TEST_DATABASE_URL"]
async fn t_snap_011_ten_thousand_postings_snapshot_equals_full_recompute() {
    // Run with:
    // KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
    //   cargo test -p kolo-store-postgres --test snapshot_parity \
    //   t_snap_011_ten_thousand -- --ignored --nocapture
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant_a = support::TenantFixture::seed(store.pool()).await;
    let tenant_b = support::TenantFixture::seed(store.pool()).await;
    let book_b = tenant_a.add_book(store.pool(), "SNAP-BOOK-B").await;

    // 9,900 ordinary postings spread over two books.
    let mut reversal_targets = Vec::new();
    for index in 1..=9_900u32 {
        let book = if index % 2 == 0 {
            tenant_a.book
        } else {
            book_b
        };
        let entry = store
            .record_entry(
                tenant_a.posting_in_book(
                    book,
                    &format!("TENK-A-{index:05}"),
                    &amount(index),
                    day(index),
                ),
                support::TEST_KEY,
            )
            .await
            .expect("seed 10k posting");
        if index <= 50 {
            reversal_targets.push((book, entry.id));
        }
    }

    // 50 reversals of the earliest entries.
    for (index, (book, target)) in reversal_targets.into_iter().enumerate() {
        let mut reversal = tenant_a.posting_in_book(
            book,
            &format!("TENK-REV-{index:03}"),
            &amount(index as u32 + 1),
            day(index as u32 + 1),
        );
        reversal.is_reversal = true;
        reversal.reversed_entry_id = target;
        reversal.reversal_reason = Some("10k parity reversal".to_owned());
        for line in &mut reversal.lines {
            line.is_debit = !line.is_debit;
        }
        store
            .record_entry(reversal, support::TEST_KEY)
            .await
            .expect("post 10k reversal");
    }

    // 50 closing-source entries; 10,000 postings in total.
    for index in 1..=50u32 {
        let mut closing =
            tenant_a.posting_in_book(book_b, &format!("TENK-CLOSE-{index:03}"), "7.00", 28);
        closing.source = "closing".to_owned();
        store
            .record_entry(closing, support::TEST_KEY)
            .await
            .expect("post 10k closing entry");
    }

    // A second tenant keeps the scan scoped.
    seed_postings(&store, &tenant_b, tenant_b.book, "TENK-B", 1, 50).await;

    let head_a = store
        .next_sequence_number(tenant_a.org)
        .await
        .expect("head A")
        - 1;
    assert_eq!(head_a, 10_000, "tenant A must hold exactly 10,000 postings");
    for account in [tenant_a.cash, tenant_a.payable] {
        for book in [tenant_a.book, book_b] {
            assert_snapshot_equals_full(
                &store,
                tenant_a.org,
                book,
                account,
                head_a,
                "10k tenant A multi-book",
            )
            .await;
        }
    }
    let head_b = store
        .next_sequence_number(tenant_b.org)
        .await
        .expect("head B")
        - 1;
    assert_snapshot_equals_full(
        &store,
        tenant_b.org,
        tenant_b.book,
        tenant_b.cash,
        head_b,
        "10k tenant B",
    )
    .await;

    let report = store
        .verify_snapshots(SnapshotScanRequest {
            organisation_id: tenant_a.org,
            book_id: None,
            account_id: None,
            through_sequence: Some(head_a),
            sample_size: Some(1_000),
        })
        .await
        .expect("verify 10k snapshots");
    assert_eq!(report.checked, 4);
    assert!(report.ok, "unexpected drift: {:?}", report.drift);
}

#[tokio::test]
async fn t_snap_013_backdated_posting_keeps_snapshot_valid_and_date_reads_are_live() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant = support::TenantFixture::seed(store.pool()).await;
    seed_postings(&store, &tenant, tenant.book, "BACK-FILL", 1, 60).await;

    let head = store.next_sequence_number(tenant.org).await.expect("head") - 1;
    store
        .build_balance_snapshot(tenant.org, tenant.book, tenant.cash, head)
        .await
        .expect("build snapshot");
    assert!(store
        .verify_balance_snapshot(tenant.org, tenant.book, tenant.cash, head)
        .await
        .expect("verify snapshot before backdate"));

    // Backdate to the first day. It receives the next sequence, so the prefix
    // snapshot at `head` remains a valid historical prefix.
    store
        .record_entry(tenant.posting("BACKDATED", "12.34", 1), support::TEST_KEY)
        .await
        .expect("post backdated entry");

    let query = |through, mode| BalanceQuery {
        organisation_id: tenant.org,
        book_id: Some(tenant.book),
        account_id: tenant.cash,
        through_sequence: through,
        mode,
    };
    assert!(
        store
            .verify_balance_snapshot(tenant.org, tenant.book, tenant.cash, head)
            .await
            .expect("verify snapshot after backdate"),
        "a backdated posting must not invalidate an existing snapshot"
    );

    let prefix = store
        .read_balance(query(Some(head), BalanceMode::Snapshot))
        .await
        .expect("snapshot at the old prefix");
    assert_eq!(prefix.snapshot_sequence, Some(head));
    assert_eq!(prefix.delta_lines, 0);

    let authoritative = store
        .read_balance(query(None, BalanceMode::Authoritative))
        .await
        .expect("authoritative head");
    let snapshot = store
        .read_balance(query(None, BalanceMode::Snapshot))
        .await
        .expect("snapshot head");
    assert_eq!(
        snapshot.net_debit_positive.format_f8(),
        authoritative.net_debit_positive.format_f8(),
        "the head read must include the backdated posting"
    );
    assert_eq!(snapshot.snapshot_sequence, Some(head));
    assert_eq!(
        snapshot.delta_lines, 1,
        "the backdated posting is the single delta after the prefix"
    );

    let from = Timestamp::parse_dotnet_o("2026-06-01T00:00:00.0000000Z").expect("from");
    let to = Timestamp::parse_dotnet_o("2026-06-02T00:00:00.0000000Z").expect("to");
    let page = store
        .list_journal_entries(JournalPageRequest {
            filter: JournalFilter {
                organisation_id: tenant.org,
                book_ids: vec![tenant.book],
                date_from: Some(from),
                date_to: Some(to),
                reference_contains: Some("BACKDATED".to_owned()),
                ..JournalFilter::default()
            },
            sort: JournalSortField::SequenceNumber,
            direction: SortDirection::Ascending,
            page_size: 20,
            reference_cursor: None,
        })
        .await
        .expect("date-filtered read");
    assert_eq!(
        page.total_count, 1,
        "date/as-of reads are live SQL and must see the backdated posting"
    );
    assert_eq!(page.items[0].reference, "BACKDATED");
}

#[tokio::test]
async fn t_snap_014_tampered_snapshot_is_reported_and_never_served() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant = support::TenantFixture::seed(store.pool()).await;
    seed_postings(&store, &tenant, tenant.book, "TAMPER", 1, 30).await;

    let head = store.next_sequence_number(tenant.org).await.expect("head") - 1;
    store
        .build_balance_snapshot(tenant.org, tenant.book, tenant.cash, head)
        .await
        .expect("build cash snapshot");
    store
        .build_balance_snapshot(tenant.org, tenant.book, tenant.payable, head)
        .await
        .expect("build payable snapshot");

    // Corrupt both the balance and the chain anchor on the cash row.
    let tampered: String = sqlx::query_scalar(
        r#"UPDATE finance."BalanceSnapshots"
           SET "NetDebitPositive" = "NetDebitPositive" + 1.00,
               "ChainHash" = repeat('f', 64)
           WHERE "OrganisationId" = $1::uuid
             AND "BookId" = $2::uuid
             AND "AccountId" = $3::uuid
             AND "ThroughSequenceNumber" = $4::bigint
           RETURNING "NetDebitPositive"::text"#,
    )
    .bind(tenant.tenant_id.clone())
    .bind(tenant.book.to_string())
    .bind(tenant.cash.to_string())
    .bind(head)
    .fetch_one(store.pool())
    .await
    .expect("tamper cash snapshot");

    let report = store
        .verify_snapshots(SnapshotScanRequest {
            organisation_id: tenant.org,
            book_id: Some(tenant.book),
            account_id: Some(tenant.cash),
            through_sequence: Some(head),
            sample_size: Some(10),
        })
        .await
        .expect("verify tampered snapshot");
    assert_eq!(report.checked, 1);
    assert!(!report.ok, "tampered balance must be reported as drift");
    assert_eq!(report.drift.len(), 1);
    let drift = &report.drift[0];
    assert_eq!(drift.account_id, tenant.cash);
    assert_eq!(drift.through_sequence, head);
    assert!(
        !drift.chain_hash_ok,
        "the tampered chain anchor must be reported"
    );
    assert_ne!(
        drift.expected.format_f8(),
        drift.stored.format_f8(),
        "the report must distinguish expected from stored"
    );

    // The tampered row must never be served: snapshot mode falls back to
    // authoritative SQL and reports no snapshot sequence.
    let authoritative = store
        .read_balance(BalanceQuery {
            organisation_id: tenant.org,
            book_id: Some(tenant.book),
            account_id: tenant.cash,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await
        .expect("authoritative read");
    let reading = store
        .read_balance(BalanceQuery {
            organisation_id: tenant.org,
            book_id: Some(tenant.book),
            account_id: tenant.cash,
            through_sequence: None,
            mode: BalanceMode::Snapshot,
        })
        .await
        .expect("snapshot read");
    assert_eq!(reading.source, BalanceSource::Authoritative);
    assert_eq!(reading.snapshot_sequence, None);
    assert_eq!(
        reading.net_debit_positive.format_f8(),
        authoritative.net_debit_positive.format_f8()
    );

    // Drift is reported, never repaired.
    let stored: String = sqlx::query_scalar(
        r#"SELECT "NetDebitPositive"::text FROM finance."BalanceSnapshots"
           WHERE "OrganisationId" = $1::uuid AND "BookId" = $2::uuid
             AND "AccountId" = $3::uuid AND "ThroughSequenceNumber" = $4::bigint"#,
    )
    .bind(tenant.tenant_id.clone())
    .bind(tenant.book.to_string())
    .bind(tenant.cash.to_string())
    .bind(head)
    .fetch_one(store.pool())
    .await
    .expect("read tampered row");
    assert_eq!(stored, tampered, "verify_snapshots must not repair the row");

    // Chain-hash-only drift (`T-SNAP-015`): the balance still matches, the
    // anchor does not.
    sqlx::query(
        r#"UPDATE finance."BalanceSnapshots"
           SET "ChainHash" = repeat('e', 64)
           WHERE "OrganisationId" = $1::uuid AND "BookId" = $2::uuid
             AND "AccountId" = $3::uuid AND "ThroughSequenceNumber" = $4::bigint"#,
    )
    .bind(tenant.tenant_id.clone())
    .bind(tenant.book.to_string())
    .bind(tenant.payable.to_string())
    .bind(head)
    .execute(store.pool())
    .await
    .expect("tamper payable chain hash");

    let chain_report = store
        .verify_snapshots(SnapshotScanRequest {
            organisation_id: tenant.org,
            book_id: Some(tenant.book),
            account_id: Some(tenant.payable),
            through_sequence: Some(head),
            sample_size: Some(10),
        })
        .await
        .expect("verify chain drift");
    assert_eq!(chain_report.checked, 1);
    assert!(!chain_report.ok);
    assert_eq!(chain_report.drift.len(), 1);
    assert!(!chain_report.drift[0].chain_hash_ok);
    assert_eq!(
        chain_report.drift[0].expected.format_f8(),
        chain_report.drift[0].stored.format_f8(),
        "a chain-only tamper keeps the stored balance"
    );

    let repeated = store
        .verify_snapshots(SnapshotScanRequest {
            organisation_id: tenant.org,
            book_id: Some(tenant.book),
            account_id: Some(tenant.payable),
            through_sequence: Some(head),
            sample_size: Some(10),
        })
        .await
        .expect("re-verify chain drift");
    assert!(
        !repeated.ok,
        "a drifted snapshot must remain drifted until an operator discards it"
    );
}

/// Runtime half of ACW3.3: a batch of postings must not scan the snapshot
/// table. The positive control proves the counter actually moves.
#[tokio::test]
async fn t_snap_012_write_path_never_scans_the_snapshot_table() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant = support::TenantFixture::seed(store.pool()).await;
    seed_postings(&store, &tenant, tenant.book, "GUARD-PRE", 1, 20).await;
    let head = store.next_sequence_number(tenant.org).await.expect("head") - 1;
    store
        .build_balance_snapshot(tenant.org, tenant.book, tenant.cash, head)
        .await
        .expect("build snapshot");

    flush_stats(store.pool()).await;
    let before = snapshot_scan_count(store.pool()).await;

    seed_postings(&store, &tenant, tenant.book, "GUARD-WRITE", 21, 70).await;

    flush_stats(store.pool()).await;
    let after = snapshot_scan_count(store.pool()).await;
    assert_eq!(
        after, before,
        "write path scanned the snapshot table: {before} -> {after}"
    );

    // Positive control: a deliberate read must move the counter, otherwise the
    // zero delta above proves nothing.
    sqlx::query_scalar::<_, i64>(r#"SELECT COUNT(*) FROM finance."BalanceSnapshots""#)
        .fetch_one(store.pool())
        .await
        .expect("deliberate snapshot read");
    flush_stats(store.pool()).await;
    let control = snapshot_scan_count(store.pool()).await;
    assert!(
        control > after,
        "snapshot scan counter did not move on a deliberate read: {after} -> {control}"
    );
}

async fn flush_stats(pool: &sqlx::PgPool) {
    sqlx::query("SELECT pg_stat_force_next_flush()")
        .execute(pool)
        .await
        .expect("force stats flush");
    // PG16 flushes table counts shortly after the next transaction end.
    tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
}

async fn snapshot_scan_count(pool: &sqlx::PgPool) -> i64 {
    sqlx::query_scalar(
        r#"SELECT COALESCE(seq_scan, 0) + COALESCE(idx_scan, 0)
           FROM pg_stat_user_tables
           WHERE schemaname = 'finance' AND relname = 'BalanceSnapshots'"#,
    )
    .fetch_one(pool)
    .await
    .expect("read snapshot scan counter")
}
