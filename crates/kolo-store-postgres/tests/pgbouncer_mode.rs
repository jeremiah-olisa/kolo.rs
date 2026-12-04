//! PgBouncer transaction-pooling mode.
//!
//! `T-DB-PGB-001` proves the adapter works with the sqlx statement cache
//! disabled and the session-level `SET` block skipped: the two things that
//! break under transaction pooling. Every table reference is already
//! schema-qualified, so no `search_path` is needed.

mod support;

use kolo_core::ports::{JournalStore, LedgerReadStore};
use kolo_core::reads::{BalanceMode, BalanceQuery};
use kolo_store_postgres::{PostgresConfig, PostgresStore};
use support::{serial, test_db_url, TenantFixture};

const PGBOUNCER_KEY: &[u8] = b"kolo-pgbouncer-test-key-000000";

#[test]
fn t_db_pgb_002_pgbouncer_forces_the_statement_cache_off() {
    let config = PostgresConfig {
        pgbouncer: true,
        statement_cache_capacity: 100,
        ..PostgresConfig::default()
    };
    assert_eq!(config.effective_statement_cache_capacity(), 0);

    let direct = PostgresConfig::default();
    assert_eq!(
        direct.effective_statement_cache_capacity(),
        direct.statement_cache_capacity
    );
}

#[tokio::test]
async fn t_db_pgb_001_unnamed_statements_write_and_read() {
    let _guard = serial().await;
    let Some(url) = test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let config = PostgresConfig {
        pgbouncer: true,
        max_connections: 2,
        ..PostgresConfig::default()
    };
    let store = PostgresStore::connect_with_config(&url, "finance", config)
        .await
        .expect("connect in pgbouncer mode");
    let fixture = TenantFixture::seed(store.pool()).await;

    let first = store
        .record_entry(fixture.posting("PGB-001", "10.00", 1), PGBOUNCER_KEY)
        .await
        .expect("first write");
    assert_eq!(first.sequence_number, 1);

    let second = store
        .record_entry(fixture.posting("PGB-002", "5.00", 2), PGBOUNCER_KEY)
        .await
        .expect("second write");
    assert_eq!(second.sequence_number, 2);

    let balance = store
        .read_balance(BalanceQuery {
            organisation_id: fixture.org,
            book_id: Some(fixture.book),
            account_id: fixture.cash,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await
        .expect("balance read");
    assert_eq!(balance.natural_balance.format_f8(), "15.00000000");
}
