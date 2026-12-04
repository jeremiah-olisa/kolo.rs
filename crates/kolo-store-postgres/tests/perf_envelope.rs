//! Performance envelope verification (`T-PERF-001`, `T-PERF-002`, `T-PERF-003`).

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use kolo_core::ports::{JournalStore, LedgerReadStore};
use kolo_core::reads::{
    BalanceMode, BalanceQuery, JournalFilter, JournalPageRequest, JournalSortField, SortDirection,
};
use kolo_store_postgres::PostgresConfig;

#[tokio::test]
async fn t_perf_001_002_50_concurrent_posts_complete_within_envelope() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        max_connections: 64,
        acquire_timeout_ms: 15_000,
        retry_deadline_ms: 15_000,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;

    // Seed 50 independent tenants so 50 concurrent writers don't serialize on one sequence chain.
    let mut fixtures = Vec::with_capacity(50);
    for _ in 0..50 {
        fixtures.push(support::TenantFixture::seed(store.pool()).await);
    }

    // Warm up 50 connections in the pool before starting the timer.
    let mut warm_conns = Vec::with_capacity(50);
    for _ in 0..50 {
        warm_conns.push(store.pool().acquire().await.expect("warm up connection"));
    }
    drop(warm_conns);

    let start = Instant::now();
    let outcomes = support::barrier_run(50, |i| {
        let store = store.clone();
        let req = fixtures[i].posting(&format!("PERF-{i:03}"), "10.00", (i as u32 % 28) + 1);
        async move {
            let t0 = Instant::now();
            let res = store.record_entry(req, support::TEST_KEY).await;
            (t0.elapsed(), res)
        }
    })
    .await;
    let total = start.elapsed();

    let mut latencies_ms: Vec<f64> = Vec::with_capacity(50);
    for (i, (dur, res)) in outcomes.into_iter().enumerate() {
        res.unwrap_or_else(|e| panic!("perf writer {i} failed: {e}"));
        latencies_ms.push(dur.as_secs_f64() * 1000.0);
    }
    latencies_ms.sort_by(|a, b| a.total_cmp(b));
    let p95 = latencies_ms[(latencies_ms.len() as f64 * 0.95) as usize - 1];
    eprintln!("T-PERF-001/002: 50 concurrent posts total={total:?}, p95={p95:.2}ms");

    if std::env::var("KOLO_STRICT_PERF").as_deref() == Ok("1") {
        assert!(
            total.as_secs_f64() < 2.0,
            "50 concurrent posts took too long: {total:?}"
        );
        assert!(p95 < 25.0, "p95 latency exceeded 25ms target: {p95:.2}ms");
    } else {
        assert!(
            total.as_secs_f64() < 15.0,
            "50 concurrent posts took too long: {total:?}"
        );
    }
    store.pool().close().await;
}

#[tokio::test]
async fn t_perf_003_mixed_read_write_throughput() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let cfg = PostgresConfig {
        max_connections: 64,
        acquire_timeout_ms: 15_000,
        retry_deadline_ms: 30_000,
        ..PostgresConfig::default()
    };
    let store = support::connect_with_timeout(&url, cfg).await;

    // Seed 32 independent tenants with one initial entry each so reads have data.
    let mut fixtures = Vec::with_capacity(32);
    for i in 0..32 {
        let f = support::TenantFixture::seed(store.pool()).await;
        store
            .record_entry(
                f.posting(&format!("INIT-{i:02}"), "10.00", 1),
                support::TEST_KEY,
            )
            .await
            .expect("seed initial entry");
        fixtures.push(Arc::new(f));
    }

    // Warm up 32 connections in the pool before starting the timer.
    let mut warm_conns = Vec::with_capacity(32);
    for _ in 0..32 {
        warm_conns.push(store.pool().acquire().await.expect("warm up connection"));
    }
    drop(warm_conns);

    let fixtures = Arc::new(fixtures);
    let counter = Arc::new(AtomicUsize::new(0));
    let total_ops = 400usize;

    let start = Instant::now();
    support::barrier_run(32, |_| {
        let store = store.clone();
        let fixtures = Arc::clone(&fixtures);
        let counter = Arc::clone(&counter);
        async move {
            loop {
                let op_idx = counter.fetch_add(1, Ordering::Relaxed);
                if op_idx >= total_ops {
                    break;
                }
                let f = &fixtures[op_idx % fixtures.len()];
                match op_idx % 3 {
                    0 => {
                        store
                            .read_balance(BalanceQuery {
                                organisation_id: f.org,
                                book_id: Some(f.book),
                                account_id: f.cash,
                                through_sequence: None,
                                mode: BalanceMode::Authoritative,
                            })
                            .await
                            .expect("read_balance");
                    }
                    1 => {
                        store
                            .list_journal_entries(JournalPageRequest {
                                filter: JournalFilter {
                                    organisation_id: f.org,
                                    book_ids: vec![f.book],
                                    ..JournalFilter::default()
                                },
                                sort: JournalSortField::SequenceNumber,
                                direction: SortDirection::Descending,
                                page_size: 20,
                                reference_cursor: None,
                            })
                            .await
                            .expect("list_journal_entries");
                    }
                    _ => {
                        let day = (op_idx as u32 % 28) + 1;
                        store
                            .record_entry(
                                f.posting(&format!("MIX-{op_idx:04}"), "10.00", day),
                                support::TEST_KEY,
                            )
                            .await
                            .expect("record_entry");
                    }
                }
            }
        }
    })
    .await;
    let elapsed = start.elapsed();
    let rps = total_ops as f64 / elapsed.as_secs_f64();
    eprintln!(
        "T-PERF-003: {total_ops} mixed ops across 32 tasks elapsed={elapsed:?}, rps={rps:.2}"
    );

    if std::env::var("KOLO_STRICT_PERF").as_deref() == Ok("1") {
        assert!(
            rps >= 300.0,
            "mixed read/write throughput below 300 RPS: {rps:.2}"
        );
    } else {
        assert!(rps > 10.0, "unexpectedly low throughput: {rps:.2}");
    }
    store.pool().close().await;
}
