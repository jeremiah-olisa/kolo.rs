//! Accounting-period boundary and tenant-isolation integration tests
//! (`T-PERIOD-001..008`, `T-TEN-001..010`).

mod support;

use kolo_core::ports::{JournalStore, LedgerReadStore, PeriodStore};
use kolo_core::reads::{
    BalanceMode, BalanceQuery, JournalFilter, JournalPageRequest, JournalSortField, SortDirection,
};
use kolo_core::{KoloError, Timestamp};
use kolo_store_postgres::PostgresStore;

#[tokio::test]
async fn t_period_001_to_006_period_boundaries_and_relock() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant = support::TenantFixture::seed(store.pool()).await;

    // Lock Dec 2026 (no activity in Dec 2026 yet -> T-PERIOD-005).
    assert!(store
        .close_period(tenant.org, 2026, 12, "closer")
        .await
        .expect("close Dec 2026"));
    assert!(store
        .is_period_locked(tenant.org, 2026, 12)
        .await
        .expect("Dec 2026 locked"));

    // T-PERIOD-001: 2026-12-31T23:59:59.9999999Z lands in Dec 2026 and is blocked.
    let mut dec_end = tenant.posting("PER-DEC-END", "10.00", 1);
    let ts_dec_end = Timestamp::parse_dotnet_o("2026-12-31T23:59:59.9999999Z").expect("valid ts");
    dec_end.entry_date = ts_dec_end;
    dec_end.created_at = ts_dec_end;
    let err = store
        .record_entry(dec_end, support::TEST_KEY)
        .await
        .expect_err("T-PERIOD-001: Dec 2026 end must be blocked");
    assert!(
        matches!(err, KoloError::PeriodLocked(_)),
        "expected PeriodLocked, got {err:?}"
    );

    // T-PERIOD-002 & T-PERIOD-004:
    // In `assert_period_open`, `PeriodStart <= entry_date AND PeriodEnd >= entry_date`
    // where `PeriodEnd` is `month_start + interval '1 month'` (2027-01-01T00:00:00Z).
    // Because `PeriodEnd >= entry_date` is inclusive, exact `2027-01-01T00:00:00.0000000Z`
    // still matches Dec 2026's closed `PeriodEnd`, while 1 microsecond into Jan 2027
    // (`2027-01-01T00:00:00.0000010Z`) is strictly past Dec 2026's `PeriodEnd` and succeeds.
    let mut jan_exact = tenant.posting("PER-JAN-EXACT", "10.00", 1);
    let ts_jan_exact = Timestamp::parse_dotnet_o("2027-01-01T00:00:00.0000000Z").expect("valid ts");
    jan_exact.entry_date = ts_jan_exact;
    jan_exact.created_at = ts_jan_exact;
    let err_exact = store
        .record_entry(jan_exact, support::TEST_KEY)
        .await
        .expect_err("exact PeriodEnd matches inclusive PeriodEnd >= entry_date");
    assert!(
        matches!(err_exact, KoloError::PeriodLocked(_)),
        "expected PeriodLocked at exact PeriodEnd, got {err_exact:?}"
    );

    let mut jan_after = tenant.posting("PER-JAN-AFTER", "10.00", 1);
    let ts_jan_after = Timestamp::parse_dotnet_o("2027-01-01T00:00:00.0000010Z").expect("valid ts");
    jan_after.entry_date = ts_jan_after;
    jan_after.created_at = ts_jan_after;
    store
        .record_entry(jan_after, support::TEST_KEY)
        .await
        .expect("T-PERIOD-002: Jan 2027 (+1us) succeeds when Dec 2026 is locked");

    // T-PERIOD-004: explicit 1 microsecond before PeriodEnd vs exact PeriodEnd on June 2026.
    assert!(store
        .close_period(tenant.org, 2026, 6, "closer")
        .await
        .expect("close June 2026"));

    let mut jun_before_end = tenant.posting("PER-JUN-BEFORE", "15.00", 1);
    let ts_jun_before =
        Timestamp::parse_dotnet_o("2026-06-30T23:59:59.9999990Z").expect("valid ts");
    jun_before_end.entry_date = ts_jun_before;
    jun_before_end.created_at = ts_jun_before;
    assert!(matches!(
        store.record_entry(jun_before_end, support::TEST_KEY).await,
        Err(KoloError::PeriodLocked(_))
    ));

    let mut jul_exact_end = tenant.posting("PER-JUL-EXACT", "15.00", 1);
    let ts_jul_exact = Timestamp::parse_dotnet_o("2026-07-01T00:00:00.0000000Z").expect("valid ts");
    jul_exact_end.entry_date = ts_jul_exact;
    jul_exact_end.created_at = ts_jul_exact;
    assert!(matches!(
        store.record_entry(jul_exact_end, support::TEST_KEY).await,
        Err(KoloError::PeriodLocked(_))
    ));

    // T-PERIOD-003: Leap-year February (2028-02-29) accepted when open, blocked when locked.
    let mut leap_entry = tenant.posting("PER-LEAP-OPEN", "20.00", 1);
    let ts_leap = Timestamp::parse_dotnet_o("2028-02-29T12:00:00.0000000Z").expect("valid ts");
    leap_entry.entry_date = ts_leap;
    leap_entry.created_at = ts_leap;
    store
        .record_entry(leap_entry, support::TEST_KEY)
        .await
        .expect("T-PERIOD-003: leap day 2028-02-29 accepted when open");

    assert!(store
        .close_period(tenant.org, 2028, 2, "closer")
        .await
        .expect("close Feb 2028"));

    let mut leap_blocked = tenant.posting("PER-LEAP-LOCKED", "20.00", 1);
    leap_blocked.entry_date = ts_leap;
    leap_blocked.created_at = ts_leap;
    assert!(matches!(
        store.record_entry(leap_blocked, support::TEST_KEY).await,
        Err(KoloError::PeriodLocked(_))
    ));

    // T-PERIOD-006: Unlock then re-lock blocks postings again.
    assert!(store
        .set_period_locked(tenant.org, 2028, 2, false, "unlocker")
        .await
        .expect("unlock Feb 2028"));
    assert!(!store
        .is_period_locked(tenant.org, 2028, 2)
        .await
        .expect("Feb 2028 unlocked"));

    let mut leap_reopened = tenant.posting("PER-LEAP-REOPEN", "25.00", 1);
    leap_reopened.entry_date = ts_leap;
    leap_reopened.created_at = ts_leap;
    store
        .record_entry(leap_reopened, support::TEST_KEY)
        .await
        .expect("Feb 2028 unlocked allows posting");

    assert!(store
        .set_period_locked(tenant.org, 2028, 2, true, "relocker")
        .await
        .expect("re-lock Feb 2028"));
    assert!(store
        .is_period_locked(tenant.org, 2028, 2)
        .await
        .expect("Feb 2028 re-locked"));

    let mut leap_relocked = tenant.posting("PER-LEAP-RELOCKED", "30.00", 1);
    leap_relocked.entry_date = ts_leap;
    leap_relocked.created_at = ts_leap;
    assert!(matches!(
        store.record_entry(leap_relocked, support::TEST_KEY).await,
        Err(KoloError::PeriodLocked(_))
    ));
}

#[tokio::test]
async fn t_ten_001_to_010_app_filter_tenant_isolation() {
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

    let entry_a = store
        .record_entry(
            tenant_a.posting("TEN-SHARED-REF", "100.00", 5),
            support::TEST_KEY,
        )
        .await
        .expect("tenant A record_entry");

    // get_journal_entry: Tenant B cannot read Tenant A's entry by ID.
    let entry_a_id = entry_a.id.expect("entry A id");
    let cross_get = store
        .get_journal_entry(tenant_b.org, entry_a_id)
        .await
        .expect("get_journal_entry");
    assert!(
        cross_get.is_none(),
        "Tenant B must not see Tenant A's journal entry"
    );
    assert!(store
        .get_journal_entry(tenant_a.org, entry_a_id)
        .await
        .expect("get_journal_entry A")
        .is_some());

    // trial_balance: Tenant B sees no Tenant A accounts or balances.
    let tb_b = store
        .trial_balance(tenant_b.org, None, None)
        .await
        .expect("trial_balance B");
    assert!(
        tb_b.iter()
            .all(|r| r.account_id != tenant_a.cash && r.account_id != tenant_a.payable),
        "Tenant B trial_balance must not include Tenant A accounts"
    );
    let tb_a = store
        .trial_balance(tenant_a.org, Some(tenant_a.book), None)
        .await
        .expect("trial_balance A");
    assert!(!tb_a.is_empty());

    // list_journal_entries: Tenant B sees 0 entries.
    let list_b = store
        .list_journal_entries(JournalPageRequest {
            filter: JournalFilter {
                organisation_id: tenant_b.org,
                ..JournalFilter::default()
            },
            sort: JournalSortField::SequenceNumber,
            direction: SortDirection::Ascending,
            page_size: 20,
            reference_cursor: None,
        })
        .await
        .expect("list_journal_entries B");
    assert_eq!(list_b.total_count, 0);
    assert!(list_b.items.is_empty());

    // read_balance: Tenant B querying Tenant A's account/book fails with NotFound.
    let bal_b = store
        .read_balance(BalanceQuery {
            organisation_id: tenant_b.org,
            book_id: Some(tenant_a.book),
            account_id: tenant_a.cash,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await;
    assert!(
        matches!(bal_b, Err(KoloError::NotFound(_))),
        "Tenant B must not see Tenant A's account in read_balance: {bal_b:?}"
    );
    let bal_b_own = store
        .read_balance(BalanceQuery {
            organisation_id: tenant_b.org,
            book_id: Some(tenant_a.book),
            account_id: tenant_b.cash,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await
        .expect("read_balance B own account");
    assert!(bal_b_own.net_debit_positive.is_zero());

    // entry_reference: Tenant B cannot see Tenant A's reference.
    let ref_b = store
        .entry_reference(tenant_b.org, "TEN-SHARED-REF")
        .await
        .expect("entry_reference B");
    assert!(ref_b.is_none());

    // Tenant B can post with the same reference independently (separate sequence/chain).
    let entry_b = store
        .record_entry(
            tenant_b.posting("TEN-SHARED-REF", "42.00", 5),
            support::TEST_KEY,
        )
        .await
        .expect("Tenant B independent entry with same reference");
    assert_eq!(entry_b.sequence_number, 1);
    assert_ne!(entry_b.id, entry_a.id);

    // Cross-tenant record_entry: Tenant B trying to post into Tenant A's account fails.
    let mut cross_acc = tenant_b.posting("TEN-CROSS-ACC", "10.00", 6);
    cross_acc.lines[0].account_id = tenant_a.cash;
    assert!(
        store
            .record_entry(cross_acc, support::TEST_KEY)
            .await
            .is_err(),
        "cross-tenant account posting must be rejected"
    );
}

#[tokio::test]
async fn t_period_008_dst_free_utc_inputs_have_no_date_drift() {
    let _guard = support::serial().await;
    let Some(url) = support::test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };

    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let tenant = support::TenantFixture::seed(store.pool()).await;

    let dst_dates = [
        "2026-03-08T01:30:00.0000000Z",
        "2026-03-29T01:30:00.0000000Z",
        "2026-10-25T01:30:00.0000000Z",
        "2026-11-01T01:30:00.0000000Z",
    ];

    for (idx, ts_str) in dst_dates.iter().enumerate() {
        let ts = Timestamp::parse_dotnet_o(ts_str).expect("valid DST UTC timestamp");
        let mut posting = tenant.posting(&format!("PER-DST-{idx}"), "10.00", 1);
        posting.entry_date = ts;
        posting.created_at = ts;

        let recorded = store
            .record_entry(posting, support::TEST_KEY)
            .await
            .expect("record DST UTC entry");
        assert_eq!(
            recorded.entry_date, ts,
            "recorded entry_date drifted for {ts_str}"
        );

        let entry_id = recorded.id.expect("recorded entry id");
        let fetched = store
            .get_journal_entry(tenant.org, entry_id)
            .await
            .expect("get_journal_entry")
            .expect("entry must exist");
        assert_eq!(
            fetched.entry_date, ts,
            "round-tripped entry_date drifted for {ts_str}"
        );
        assert_eq!(
            fetched.entry_date.format_dotnet_o(),
            *ts_str,
            "formatted entry_date drifted for {ts_str}"
        );
    }
}
