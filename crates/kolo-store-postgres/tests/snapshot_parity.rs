//! Snapshot vs authoritative balance parity integration tests (`T-SNAP-001..003`).

mod support;

use kolo_core::ports::{JournalStore, LedgerReadStore};
use kolo_core::reads::{BalanceMode, BalanceQuery};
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
