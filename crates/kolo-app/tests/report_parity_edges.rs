//! Postgres-backed integration tests for report parity, edge cases, and
//! full-year period closing (`T-DB-010`, `T-DIFF-EDGE-001..004`, `T-PERIOD-007`).

use std::collections::BTreeMap;
use std::sync::Arc;

use kolo_core::ports::{
    FixedClock, LedgerAuditStore, LedgerReadStore, NoopAuditSink, StaticAuthz,
    StaticHashKeyProvider,
};
use kolo_core::reads::{
    BalanceQuery, JournalFilter, JournalPageRequest, JournalSortField, SortDirection,
};
use kolo_core::records::{recompute_entry_balances, JournalEntryV3};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Money, Principal, Timestamp};
use kolo_server::build_context;
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

const TEST_HMAC_KEY: &[u8] = b"kolo-report-parity-hmac-key-0000";

async fn connect_store() -> Option<PostgresStore> {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return None;
    };
    Some(
        PostgresStore::connect(&url, "finance")
            .await
            .expect("connect to KOLO_TEST_DATABASE_URL"),
    )
}

fn build_ledger(
    store: &PostgresStore,
    tenant: &str,
    config: LedgerConfig,
    now_iso: &str,
) -> Ledger {
    let mut context = build_context(
        config,
        Principal::new(
            LedgerId::parse_dotnet_str("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").unwrap(),
            Some(LedgerId::parse_dotnet_str(tenant).unwrap()),
        ),
        Arc::new(StaticAuthz::allow_all()),
        Arc::new(NoopAuditSink),
        Arc::new(store.clone()),
        Arc::new(StaticHashKeyProvider::new(
            Some("dev-key".to_owned()),
            TEST_HMAC_KEY.to_vec(),
        )),
    )
    .with_reads(Arc::new(store.clone()))
    .with_journal_store(Arc::new(store.clone()))
    .with_audit_store(Arc::new(store.clone()))
    .with_period_store(Arc::new(store.clone()));
    context.clock = Arc::new(FixedClock(Timestamp::parse_dotnet_o(now_iso).unwrap()));
    default_ledger(context).expect("default_ledger")
}

async fn seed_book(pool: &PgPool, tenant: &str, code_prefix: &str) -> String {
    let book = Uuid::now_v7().to_string();
    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES ('{book}','{code_prefix}','{code_prefix}-{book}','NGN','General','{tenant}',true,now());
"#
    );
    sqlx::raw_sql(&sql).execute(pool).await.expect("seed_book");
    book
}

#[allow(clippy::too_many_arguments)]
async fn seed_account(
    pool: &PgPool,
    tenant: &str,
    code: &str,
    name: &str,
    account_type: &str,
    allow_negative: bool,
    allow_contra_normal: bool,
    minimum_balance: Option<&str>,
) -> String {
    let id = Uuid::now_v7().to_string();
    let min_sql = match minimum_balance {
        Some(v) => format!("{v}::numeric"),
        None => "NULL".to_owned(),
    };
    let sql = format!(
        r#"
INSERT INTO finance."Accounts" (
    "Id","Code","Name","Type","Currency","OrganisationId",
    "IsSystem","AllowNegativeBalance","AllowContraNormalPosting","MinimumBalance",
    "CreatedAt","UpdatedAt"
)
VALUES (
    '{id}','{code}','{name}','{account_type}','NGN','{tenant}',
    false,{allow_negative},{allow_contra_normal},{min_sql},
    now(),now()
);
"#
    );
    sqlx::raw_sql(&sql)
        .execute(pool)
        .await
        .expect("seed_account");
    id
}

fn entry_payload(
    book: &str,
    reference: &str,
    entry_date: Option<&str>,
    lines: Vec<(&str, &str, &str)>,
) -> serde_json::Value {
    let json_lines: Vec<serde_json::Value> = lines
        .into_iter()
        .map(|(account_id, amount, entry_type)| {
            json!({
                "accountId": account_id,
                "amount": amount,
                "entryType": entry_type,
                "currency": "NGN"
            })
        })
        .collect();
    let mut obj = json!({
        "bookId": book,
        "reference": reference,
        "description": format!("Scenario {reference}"),
        // Reporting-parity fixtures deliberately overdraw accounts to exercise
        // negative balances; only the debit-sufficiency guard is disabled.
        "checkBalance": false,
        "lines": json_lines,
    });
    if let Some(dt) = entry_date {
        obj["entryDate"] = json!(dt);
    }
    obj
}

async fn fetch_all_entries(store: &PostgresStore, org: LedgerId) -> Vec<JournalEntryV3> {
    let mut entries = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = store
            .list_journal_entries(JournalPageRequest {
                filter: JournalFilter {
                    organisation_id: Some(org),
                    ..JournalFilter::default()
                },
                sort: JournalSortField::SequenceNumber,
                direction: SortDirection::Ascending,
                page_size: 200,
                reference_cursor: cursor.clone(),
            })
            .await
            .expect("list_journal_entries");
        entries.extend(page.items);
        if !page.has_next {
            break;
        }
        cursor = page.next_reference;
    }
    entries
}

/// Assert that `read_balance`, `trial_balance` (store & service), `recompute_entry_balances`,
/// and `audit.verify_integrity` (store & service) all agree for `tenant`.
async fn assert_full_parity(
    store: &PostgresStore,
    ledger: &Ledger,
    tenant: &str,
    account_ids: &[&str],
    book_scope: Option<&str>,
    label: &str,
) {
    let org = LedgerId::parse_dotnet_str(tenant).unwrap();
    let book_lid = book_scope.map(|b| LedgerId::parse_dotnet_str(b).unwrap());

    // 1. Authoritative read_balance per account
    let mut auth_balances: BTreeMap<LedgerId, Money> = BTreeMap::new();
    for acct_str in account_ids {
        let acct_id = LedgerId::parse_dotnet_str(acct_str).unwrap();
        let reading = store
            .read_balance(BalanceQuery::authoritative(Some(org), book_lid, acct_id))
            .await
            .unwrap_or_else(|e| panic!("{label}: read_balance failed for {acct_str}: {e:?}"));
        auth_balances.insert(acct_id, reading.natural_balance);
    }

    // 2. Store trial_balance matches read_balance and balances to 0 (debits == credits)
    let tb_rows = store
        .trial_balance(Some(org), book_lid, None)
        .await
        .unwrap_or_else(|e| panic!("{label}: store.trial_balance failed: {e:?}"));

    let zero = Money::from_units(0, Money::DEFAULT_SCALE);
    let mut total_debit = zero;
    let mut total_credit = zero;
    let mut tb_map: BTreeMap<LedgerId, Money> = BTreeMap::new();
    for row in &tb_rows {
        total_debit = total_debit.checked_add(row.debit).unwrap();
        total_credit = total_credit.checked_add(row.credit).unwrap();
        tb_map.insert(row.account_id, row.balance);
    }
    assert_eq!(
        total_debit, total_credit,
        "{label}: trial_balance debits ({total_debit}) != credits ({total_credit})"
    );

    for (acct_id, auth_bal) in &auth_balances {
        let tb_bal = tb_map.get(acct_id).copied().unwrap_or(zero);
        assert_eq!(
            *auth_bal, tb_bal,
            "{label}: read_balance ({auth_bal}) != trial_balance ({tb_bal}) for {acct_id}"
        );
    }

    // 3. Service reporting.trial_balance agrees with store.trial_balance
    let tb_payload = match book_scope {
        Some(b) => json!({ "bookId": b }),
        None => json!({}),
    };
    let svc_tb = ledger
        .call("reporting.trial_balance", tb_payload)
        .await
        .unwrap_or_else(|e| panic!("{label}: reporting.trial_balance failed: {e:?}"));
    let svc_accounts = svc_tb["accounts"]
        .as_array()
        .expect("reporting.trial_balance accounts array");
    assert_eq!(
        svc_accounts.len(),
        tb_rows.len(),
        "{label}: service vs store trial_balance row count"
    );

    // 4. recompute_entry_balances reports zero drift
    let entries = fetch_all_entries(store, org).await;
    let recompute = recompute_entry_balances(&entries)
        .unwrap_or_else(|e| panic!("{label}: recompute_entry_balances failed: {e:?}"));
    assert!(
        recompute.drift.is_empty(),
        "{label}: expected zero balance drift, got {:?}",
        recompute.drift
    );

    // 5. audit_integrity (store & service) passes cleanly
    let hash_keys = StaticHashKeyProvider::new(Some("dev-key".to_owned()), TEST_HMAC_KEY.to_vec());
    let store_audit = store
        .audit_integrity(Some(org), &hash_keys)
        .await
        .unwrap_or_else(|e| panic!("{label}: store.audit_integrity failed: {e:?}"));
    assert!(
        store_audit.ok(),
        "{label}: store.audit_integrity failures: {:?}",
        store_audit.failures
    );

    let svc_audit = ledger
        .call("audit.verify_integrity", json!({}))
        .await
        .unwrap_or_else(|e| panic!("{label}: audit.verify_integrity failed: {e:?}"));
    assert_eq!(
        svc_audit["failures"].as_array().unwrap().len(),
        0,
        "{label}: service audit.verify_integrity failures: {svc_audit}"
    );
}

#[tokio::test]
async fn t_db_010_ten_seed_scenarios_match_authoritative_balances_and_audit() {
    let Some(store) = connect_store().await else {
        return;
    };
    let pool = store.pool();

    // Scenario 1: Basic Asset + Liability posting
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S1").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let payable = seed_account(
            pool,
            &tenant,
            "2000",
            "Payable",
            "Liability",
            false,
            false,
            None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S1-001",
                    None,
                    vec![(&cash, "250.00", "Debit"), (&payable, "250.00", "Credit")],
                ),
            )
            .await
            .expect("S1 post");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &payable],
            None,
            "Scenario 1",
        )
        .await;
    }

    // Scenario 2: Equity & Revenue postings
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S2").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let equity = seed_account(
            pool, &tenant, "3000", "Capital", "Equity", false, false, None,
        )
        .await;
        let revenue = seed_account(
            pool, &tenant, "4000", "Sales", "Revenue", false, false, None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S2-CAP",
                    None,
                    vec![(&cash, "1000.00", "Debit"), (&equity, "1000.00", "Credit")],
                ),
            )
            .await
            .expect("S2 capital");
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S2-REV",
                    None,
                    vec![(&cash, "450.50", "Debit"), (&revenue, "450.50", "Credit")],
                ),
            )
            .await
            .expect("S2 revenue");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &equity, &revenue],
            None,
            "Scenario 2",
        )
        .await;
    }

    // Scenario 3: Expense posting after funding cash
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S3").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let equity = seed_account(
            pool, &tenant, "3000", "Capital", "Equity", false, false, None,
        )
        .await;
        let expense =
            seed_account(pool, &tenant, "5000", "Rent", "Expense", false, false, None).await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S3-FUND",
                    None,
                    vec![(&cash, "500.00", "Debit"), (&equity, "500.00", "Credit")],
                ),
            )
            .await
            .expect("S3 fund");
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S3-EXP",
                    None,
                    vec![(&expense, "175.25", "Debit"), (&cash, "175.25", "Credit")],
                ),
            )
            .await
            .expect("S3 expense");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &equity, &expense],
            None,
            "Scenario 3",
        )
        .await;
    }

    // Scenario 4: Multi-line split posting (multiple debits and multiple credits)
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S4").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let ar = seed_account(pool, &tenant, "1100", "AR", "Asset", false, false, None).await;
        let tax = seed_account(
            pool,
            &tenant,
            "2100",
            "VAT Payable",
            "Liability",
            false,
            false,
            None,
        )
        .await;
        let revenue = seed_account(
            pool, &tenant, "4000", "Sales", "Revenue", false, false, None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S4-SPLIT",
                    None,
                    vec![
                        (&cash, "120.00", "Debit"),
                        (&ar, "80.00", "Debit"),
                        (&revenue, "180.00", "Credit"),
                        (&tax, "20.00", "Credit"),
                    ],
                ),
            )
            .await
            .expect("S4 split");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &ar, &revenue, &tax],
            None,
            "Scenario 4",
        )
        .await;
    }

    // Scenario 5: Posting + Reversal
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S5").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let revenue = seed_account(
            pool, &tenant, "4000", "Sales", "Revenue", false, false, None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S5-BASE",
                    None,
                    vec![(&cash, "300.00", "Debit"), (&revenue, "300.00", "Credit")],
                ),
            )
            .await
            .expect("S5 base");
        let errant = ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S5-ERR",
                    None,
                    vec![(&cash, "99.00", "Debit"), (&revenue, "99.00", "Credit")],
                ),
            )
            .await
            .expect("S5 errant");
        ledger
            .call(
                "journal.reverse_entry",
                json!({ "entryId": errant["id"], "reason": "Reversal scenario" }),
            )
            .await
            .expect("S5 reverse");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &revenue],
            None,
            "Scenario 5",
        )
        .await;
    }

    // Scenario 6: Contra-normal opt-in
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S6").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let contra_rev = seed_account(
            pool,
            &tenant,
            "4900",
            "Sales Returns",
            "Revenue",
            true,
            true,
            None,
        )
        .await;
        let revenue = seed_account(
            pool, &tenant, "4000", "Sales", "Revenue", false, false, None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S6-SALE",
                    None,
                    vec![(&cash, "400.00", "Debit"), (&revenue, "400.00", "Credit")],
                ),
            )
            .await
            .expect("S6 sale");
        // Debit Revenue (contra-normal) and credit Cash
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S6-RET",
                    None,
                    vec![(&contra_rev, "40.00", "Debit"), (&cash, "40.00", "Credit")],
                ),
            )
            .await
            .expect("S6 contra return");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &revenue, &contra_rev],
            None,
            "Scenario 6",
        )
        .await;
    }

    // Scenario 7: Minimum balance floor enforcement + valid withdrawal
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S7").await;
        let cash = seed_account(
            pool,
            &tenant,
            "1000",
            "Cash Reserve",
            "Asset",
            false,
            true,
            Some("50.00"),
        )
        .await;
        let equity = seed_account(
            pool, &tenant, "3000", "Capital", "Equity", false, false, None,
        )
        .await;
        let expense =
            seed_account(pool, &tenant, "5000", "Fees", "Expense", false, false, None).await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S7-DEP",
                    None,
                    vec![(&cash, "200.00", "Debit"), (&equity, "200.00", "Credit")],
                ),
            )
            .await
            .expect("S7 deposit");
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S7-OK",
                    None,
                    vec![(&expense, "150.00", "Debit"), (&cash, "150.00", "Credit")],
                ),
            )
            .await
            .expect("S7 leaves exactly 50.00");
        let breach = ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S7-BREACH",
                    None,
                    vec![(&expense, "1.00", "Debit"), (&cash, "1.00", "Credit")],
                ),
            )
            .await;
        assert!(
            matches!(breach, Err(KoloError::Validation(_))),
            "expected minimum balance floor rejection, got {breach:?}"
        );

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &equity, &expense],
            None,
            "Scenario 7",
        )
        .await;
    }

    // Scenario 8: Negative balance allowed
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S8").await;
        let overdraft = seed_account(
            pool,
            &tenant,
            "1010",
            "Overdraft Cash",
            "Asset",
            true,
            false,
            None,
        )
        .await;
        let expense =
            seed_account(pool, &tenant, "5000", "Ops", "Expense", false, false, None).await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S8-OD",
                    None,
                    vec![
                        (&expense, "125.00", "Debit"),
                        (&overdraft, "125.00", "Credit"),
                    ],
                ),
            )
            .await
            .expect("S8 overdraft");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&overdraft, &expense],
            None,
            "Scenario 8",
        )
        .await;
    }

    // Scenario 9: Multi-book isolation within same tenant
    {
        let tenant = Uuid::now_v7().to_string();
        let book_a = seed_book(pool, &tenant, "S9A").await;
        let book_b = seed_book(pool, &tenant, "S9B").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let revenue = seed_account(
            pool, &tenant, "4000", "Sales", "Revenue", false, false, None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book_a,
                    "S9-A1",
                    None,
                    vec![(&cash, "111.00", "Debit"), (&revenue, "111.00", "Credit")],
                ),
            )
            .await
            .expect("S9 book_a");
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book_b,
                    "S9-B1",
                    None,
                    vec![(&cash, "222.00", "Debit"), (&revenue, "222.00", "Credit")],
                ),
            )
            .await
            .expect("S9 book_b");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &revenue],
            Some(&book_a),
            "Scenario 9 Book A",
        )
        .await;
        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &revenue],
            Some(&book_b),
            "Scenario 9 Book B",
        )
        .await;
        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &revenue],
            None,
            "Scenario 9 Tenant-Wide",
        )
        .await;
    }

    // Scenario 10: Full 5-class ledger with splits + reversal + expense
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "S10").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let payable =
            seed_account(pool, &tenant, "2000", "AP", "Liability", false, false, None).await;
        let equity = seed_account(
            pool, &tenant, "3000", "Equity", "Equity", false, false, None,
        )
        .await;
        let revenue = seed_account(
            pool, &tenant, "4000", "Revenue", "Revenue", false, false, None,
        )
        .await;
        let expense = seed_account(
            pool, &tenant, "5000", "Expense", "Expense", false, false, None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S10-1",
                    None,
                    vec![(&cash, "800.00", "Debit"), (&equity, "800.00", "Credit")],
                ),
            )
            .await
            .expect("S10-1");
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S10-2",
                    None,
                    vec![
                        (&cash, "300.00", "Debit"),
                        (&revenue, "250.00", "Credit"),
                        (&payable, "50.00", "Credit"),
                    ],
                ),
            )
            .await
            .expect("S10-2");
        let to_rev = ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S10-3",
                    None,
                    vec![(&expense, "100.00", "Debit"), (&cash, "100.00", "Credit")],
                ),
            )
            .await
            .expect("S10-3");
        ledger
            .call(
                "journal.reverse_entry",
                json!({ "entryId": to_rev["id"], "reason": "Wrong expense" }),
            )
            .await
            .expect("S10-3 rev");
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "S10-4",
                    None,
                    vec![(&expense, "65.00", "Debit"), (&cash, "65.00", "Credit")],
                ),
            )
            .await
            .expect("S10-4");

        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &payable, &equity, &revenue, &expense],
            None,
            "Scenario 10",
        )
        .await;
    }
}

#[tokio::test]
async fn t_diff_edge_001_to_004_and_t_period_007_closed_year_and_edges() {
    let Some(store) = connect_store().await else {
        return;
    };
    let pool = store.pool();

    // T-DIFF-EDGE-001: Negative balances
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "EDGE1").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", true, false, None).await;
        let expense = seed_account(
            pool, &tenant, "5000", "Expense", "Expense", false, false, None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "EDGE-001",
                    None,
                    vec![(&expense, "75.00", "Debit"), (&cash, "75.00", "Credit")],
                ),
            )
            .await
            .expect("EDGE-001 post");

        let org = LedgerId::parse_dotnet_str(&tenant).unwrap();
        let cash_id = LedgerId::parse_dotnet_str(&cash).unwrap();
        let bal = store
            .read_balance(BalanceQuery::authoritative(Some(org), None, cash_id))
            .await
            .expect("EDGE-001 read_balance");
        assert_eq!(
            bal.natural_balance,
            "-75.00000000".parse::<Money>().unwrap()
        );
        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &expense],
            None,
            "T-DIFF-EDGE-001",
        )
        .await;
    }

    // T-DIFF-EDGE-002: Contra accounts
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "EDGE2").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", true, false, None).await;
        let contra_rev = seed_account(
            pool,
            &tenant,
            "4900",
            "Allowance / Contra Revenue",
            "Revenue",
            true,
            true,
            None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book,
                    "EDGE-002",
                    None,
                    vec![(&contra_rev, "60.00", "Debit"), (&cash, "60.00", "Credit")],
                ),
            )
            .await
            .expect("EDGE-002 post");

        let org = LedgerId::parse_dotnet_str(&tenant).unwrap();
        let contra_id = LedgerId::parse_dotnet_str(&contra_rev).unwrap();
        let bal = store
            .read_balance(BalanceQuery::authoritative(Some(org), None, contra_id))
            .await
            .expect("EDGE-002 read_balance");
        assert_eq!(
            bal.natural_balance,
            "-60.00000000".parse::<Money>().unwrap()
        );
        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[&cash, &contra_rev],
            None,
            "T-DIFF-EDGE-002",
        )
        .await;
    }

    // T-DIFF-EDGE-003: Multi-book tenant books.reconcile
    {
        let tenant = Uuid::now_v7().to_string();
        let book_a = seed_book(pool, &tenant, "RECA").await;
        let book_b = seed_book(pool, &tenant, "RECB").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", false, false, None).await;
        let revenue = seed_account(
            pool, &tenant, "4000", "Revenue", "Revenue", false, false, None,
        )
        .await;
        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );

        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book_a,
                    "REC-A1",
                    None,
                    vec![(&cash, "150.00", "Debit"), (&revenue, "150.00", "Credit")],
                ),
            )
            .await
            .expect("REC-A1");
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book_b,
                    "REC-B1",
                    None,
                    vec![(&cash, "150.00", "Debit"), (&revenue, "150.00", "Credit")],
                ),
            )
            .await
            .expect("REC-B1");

        let balanced = ledger
            .call(
                "books.reconcile",
                json!({ "sourceBookId": book_a, "targetBookId": book_b }),
            )
            .await
            .expect("books.reconcile balanced");
        assert_eq!(balanced["is_balanced"], true);
        assert!(balanced["differences"].as_array().unwrap().is_empty());

        // Introduce a difference in book_b
        ledger
            .call(
                "journal.record_entry",
                entry_payload(
                    &book_b,
                    "REC-B2",
                    None,
                    vec![(&cash, "25.00", "Debit"), (&revenue, "25.00", "Credit")],
                ),
            )
            .await
            .expect("REC-B2");

        let unbalanced = ledger
            .call(
                "books.reconcile",
                json!({ "sourceBookId": book_a, "targetBookId": book_b }),
            )
            .await
            .expect("books.reconcile unbalanced");
        assert_eq!(unbalanced["is_balanced"], false);
        assert!(!unbalanced["differences"].as_array().unwrap().is_empty());
    }

    // T-PERIOD-007 & T-DIFF-EDGE-004: Closed year (12 months of 2026)
    {
        let tenant = Uuid::now_v7().to_string();
        let book = seed_book(pool, &tenant, "FY26").await;
        let cash = seed_account(pool, &tenant, "1000", "Cash", "Asset", true, false, None).await;
        let income_summary = seed_account(
            pool,
            &tenant,
            "3000",
            "Income Summary",
            "Equity",
            true,
            true,
            None,
        )
        .await;
        let retained_earnings = seed_account(
            pool,
            &tenant,
            "3100",
            "Retained Earnings",
            "Equity",
            true,
            true,
            None,
        )
        .await;
        let revenue =
            seed_account(pool, &tenant, "4000", "Sales", "Revenue", true, true, None).await;
        let expense = seed_account(
            pool,
            &tenant,
            "5000",
            "Operating Expense",
            "Expense",
            true,
            true,
            None,
        )
        .await;

        let ledger = build_ledger(
            &store,
            &tenant,
            LedgerConfig::default(),
            "2026-12-31T23:59:59.0000000Z",
        );
        let mut last_posted_entry_id = String::new();

        for month in 1..=12u32 {
            let entry_date = format!("2026-{month:02}-15T12:00:00.0000000Z");
            let rev_res = ledger
                .call(
                    "journal.record_entry",
                    entry_payload(
                        &book,
                        &format!("FY26-REV-{month:02}"),
                        Some(&entry_date),
                        vec![(&cash, "100.00", "Debit"), (&revenue, "100.00", "Credit")],
                    ),
                )
                .await
                .expect("post monthly revenue");
            last_posted_entry_id = rev_res["id"].as_str().unwrap().to_owned();

            ledger
                .call(
                    "journal.record_entry",
                    entry_payload(
                        &book,
                        &format!("FY26-EXP-{month:02}"),
                        Some(&entry_date),
                        vec![(&expense, "40.00", "Debit"), (&cash, "40.00", "Credit")],
                    ),
                )
                .await
                .expect("post monthly expense");
        }

        let mut last_closing_entry_id = String::new();
        for month in 1..=12i32 {
            let close_res = ledger
                .call(
                    "closing.close_period",
                    json!({ "year": 2026, "month": month, "bookId": book }),
                )
                .await
                .unwrap_or_else(|e| panic!("close_period month {month} failed: {e:?}"));
            assert_eq!(close_res["locked"], true);
            if let Some(last) = close_res["entries"].as_array().and_then(|arr| arr.last()) {
                last_closing_entry_id = last["id"].as_str().unwrap().to_owned();
            }
        }

        let org = LedgerId::parse_dotnet_str(&tenant).unwrap();
        let zero = Money::from_units(0, Money::DEFAULT_SCALE);

        // Income Summary (3000) nets to 0
        let is_bal = store
            .read_balance(BalanceQuery::authoritative(
                Some(org),
                None,
                LedgerId::parse_dotnet_str(&income_summary).unwrap(),
            ))
            .await
            .expect("Income Summary balance");
        assert_eq!(is_bal.natural_balance, zero, "Income Summary must net to 0");

        // Retained Earnings (3100) equals net income: 12 * (100 - 40) = 720.00
        let re_bal = store
            .read_balance(BalanceQuery::authoritative(
                Some(org),
                None,
                LedgerId::parse_dotnet_str(&retained_earnings).unwrap(),
            ))
            .await
            .expect("Retained Earnings balance");
        assert_eq!(
            re_bal.natural_balance,
            "720.00000000".parse::<Money>().unwrap(),
            "Retained Earnings must equal net income"
        );

        // Revenue (4000) and Expense (5000) net to 0 after closing
        let rev_bal = store
            .read_balance(BalanceQuery::authoritative(
                Some(org),
                None,
                LedgerId::parse_dotnet_str(&revenue).unwrap(),
            ))
            .await
            .expect("Revenue balance");
        assert_eq!(rev_bal.natural_balance, zero, "Revenue must net to 0");

        let exp_bal = store
            .read_balance(BalanceQuery::authoritative(
                Some(org),
                None,
                LedgerId::parse_dotnet_str(&expense).unwrap(),
            ))
            .await
            .expect("Expense balance");
        assert_eq!(exp_bal.natural_balance, zero, "Expense must net to 0");

        // reporting.trial_balance, recompute_entry_balances, and audit.verify_integrity
        assert_full_parity(
            &store,
            &ledger,
            &tenant,
            &[
                &cash,
                &income_summary,
                &retained_earnings,
                &revenue,
                &expense,
            ],
            Some(&book),
            "T-PERIOD-007",
        )
        .await;

        // reporting.general_ledger passes cleanly for Cash, Income Summary, Retained Earnings
        for (name, acct) in [
            ("Cash", &cash),
            ("Income Summary", &income_summary),
            ("Retained Earnings", &retained_earnings),
        ] {
            let gl = ledger
                .call(
                    "reporting.general_ledger",
                    json!({ "accountId": acct, "bookId": book }),
                )
                .await
                .unwrap_or_else(|e| panic!("general_ledger {name} failed: {e:?}"));
            assert!(
                !gl["lines"].as_array().unwrap().is_empty(),
                "general_ledger for {name} must have lines"
            );
        }

        // reporting.journal_entry_detail passes cleanly for posted and closing entries
        for entry_id in [&last_posted_entry_id, &last_closing_entry_id] {
            let detail = ledger
                .call(
                    "reporting.journal_entry_detail",
                    json!({ "entryId": entry_id }),
                )
                .await
                .unwrap_or_else(|e| panic!("journal_entry_detail {entry_id} failed: {e:?}"));
            assert_eq!(detail["id"], entry_id.as_str());
        }
    }
}
