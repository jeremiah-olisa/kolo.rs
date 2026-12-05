//! EXPLAIN evidence for every read predicate.
//!
//! Each `T-EXPLAIN-*` case runs `EXPLAIN (FORMAT JSON)` for the SQL the store
//! issues, asserts that the plan reaches the large journal tables through an
//! index (never a sequential scan), writes the plan to
//! a directory, and proves tenant B sees zero rows
//! of tenant A's data for the same predicate.
//!
//! Run with a disposable database that has `0001`-`0005` applied:
//!
//! ```bash
//! KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
//!   cargo test -p kolo-store-postgres --test explain_plans -- --nocapture
//! ```

mod support;

use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use kolo_core::ports::LedgerReadStore;
use kolo_core::reads::{BalanceMode, BalanceQuery};
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use sqlx::{Connection, PgConnection, PgPool};
use support::{serial, test_db_url, TenantFixture};

/// Keep a minimum amount of unrelated journal volume so tenant filters stay
/// selective even on a freshly migrated database. The probe is skipped once
/// the table already has enough rows, so repeated runs do not grow forever.
const NOISE_THRESHOLD: i64 = 10_000;
const NOISE_ENTRIES: i64 = 5_000;
const TENANT_ENTRIES: i64 = 300;
const TENANT_B_ENTRIES: i64 = 2;
/// Enough prefixes that the functional lookup index beats a table scan; a
/// handful of rows would (correctly) be read with a sequential scan.
const SNAPSHOT_FIXTURE_ROWS: i64 = 2_000;

const LARGE_TABLES: [&str; 2] = ["JournalEntries", "JournalLines"];
const INDEX_NODES: [&str; 3] = ["Index Scan", "Index Only Scan", "Bitmap Index Scan"];

#[tokio::test]
async fn read_predicates_use_indexes_and_are_tenant_scoped() {
    let _guard = serial().await;
    let Some(url) = test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let pool = store.pool();

    let tenant_a = TenantFixture::seed(pool).await;
    let tenant_b = TenantFixture::seed(pool).await;
    let book_a2 = tenant_a.add_book(pool, "RECON").await;

    seed_entries(pool, &tenant_a, TENANT_ENTRIES, "2026-06-01", "ok", true).await;
    seed_entries(
        pool,
        &tenant_b,
        TENANT_B_ENTRIES,
        "2026-07-15",
        "other",
        false,
    )
    .await;
    seed_snapshots(pool, &tenant_a, SNAPSHOT_FIXTURE_ROWS).await;
    ensure_noise(pool).await;
    analyze(pool).await;

    let a = Ids::of(&tenant_a);
    let b = Ids::of(&tenant_b);
    let recon = book_a2.to_string();

    let cases = list_cases(&a, &b);
    for case in &cases {
        let plan = explain(pool, &case.sql).await;
        assert_index_plan(case.id, case.name, &plan);
        write_plan(case.name, &plan);
        let leaked = count(pool, &case.isolation_sql).await;
        assert_eq!(
            leaked, 0,
            "{}: tenant B saw {leaked} of tenant A's rows",
            case.id
        );
        eprintln!("{} {}: tenant B sees 0 rows", case.id, case.name);
    }

    let general_ledger = general_ledger_sql(&a);
    let plan = explain(pool, &general_ledger).await;
    assert_index_plan("T-EXPLAIN-007", "general_ledger", &plan);
    write_plan("general_ledger", &plan);
    assert_eq!(
        count(
            pool,
            &format!(
                r#"SELECT count(*) FROM finance."JournalLines" l
               JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
               WHERE l."AccountId" = '{cash}'::uuid
                 AND e."OrganisationId" = '{tenant_b}'::uuid"#,
                cash = a.cash,
                tenant_b = b.tenant
            )
        )
        .await,
        0,
        "T-EXPLAIN-007: tenant B must not see tenant A's ledger rows"
    );
    eprintln!("T-EXPLAIN-007 general_ledger: tenant B sees 0 rows");

    let trial_balance = trial_balance_sql(&a, Some(&a.book), Some(("2026-06-01", "2026-07-01")));
    let plan = explain(pool, &trial_balance).await;
    assert_index_plan("T-EXPLAIN-008", "trial_balance", &plan);
    write_plan("trial_balance", &plan);
    let cross_tenant = count(
        pool,
        &format!(
            r#"SELECT count(*) FROM ({body}) q
               WHERE q.account_id IN ('{cash}','{payable}','{revenue}')"#,
            body = trial_balance_sql(&b, Some(&a.book), Some(("2026-06-01", "2026-07-01"))),
            cash = a.cash,
            payable = a.payable,
            revenue = a.revenue
        ),
    )
    .await;
    assert_eq!(
        cross_tenant, 0,
        "T-EXPLAIN-008: tenant B's trial balance leaked tenant A accounts"
    );
    eprintln!("T-EXPLAIN-008 trial_balance: tenant B sees 0 of tenant A's accounts");

    let deltas = deltas_sql(&a);
    let plan = explain(pool, &deltas).await;
    assert_index_plan("T-EXPLAIN-009", "accounts_get_balance", &plan);
    write_plan("accounts_get_balance", &plan);
    let b_balance = store
        .read_balance(BalanceQuery {
            organisation_id: b.org,
            book_id: Some(a.book_id),
            account_id: a.cash_id,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await;
    assert!(
        b_balance.is_err(),
        "T-EXPLAIN-009: tenant B read tenant A's balance: {b_balance:?}"
    );
    eprintln!("T-EXPLAIN-009 accounts_get_balance: tenant B is rejected");

    let snapshot = latest_snapshot_sql(&a);
    let plan = explain(pool, &snapshot).await;
    assert_index_plan("T-EXPLAIN-010", "accounts_get_balance_snapshot", &plan);
    write_plan("accounts_get_balance_snapshot", &plan);
    eprintln!("T-EXPLAIN-010 accounts_get_balance_snapshot: index lookup");

    let reconcile_source = trial_balance_sql(&a, Some(&a.book), None);
    let reconcile_target = trial_balance_sql(&a, Some(&recon), None);
    let source_plan = explain(pool, &reconcile_source).await;
    let target_plan = explain(pool, &reconcile_target).await;
    assert_index_plan("T-EXPLAIN-011", "books_reconcile(source)", &source_plan);
    assert_index_plan("T-EXPLAIN-011", "books_reconcile(target)", &target_plan);
    write_plan(
        "books_reconcile",
        &json!({"source": source_plan, "target": target_plan}),
    );
    let report = store
        .reconcile_books(b.org, a.book_id, a.book_id)
        .await
        .expect("reconcile as tenant B");
    let a_accounts = [a.cash_id, a.payable_id, a.revenue_id];
    assert!(
        report
            .differences
            .iter()
            .all(|row| !a_accounts.contains(&row.account_id)),
        "T-EXPLAIN-011: tenant B reconciled tenant A's accounts: {report:?}"
    );
    assert_eq!(report.total_difference.format_f8(), "0.00000000");
    eprintln!("T-EXPLAIN-011 books_reconcile: tenant B sees no tenant A differences");
}

struct Ids {
    tenant: String,
    org: Option<kolo_core::LedgerId>,
    book: String,
    book_id: kolo_core::LedgerId,
    cash: String,
    cash_id: kolo_core::LedgerId,
    payable: String,
    payable_id: kolo_core::LedgerId,
    revenue: String,
    revenue_id: kolo_core::LedgerId,
}

impl Ids {
    fn of(fixture: &TenantFixture) -> Self {
        Self {
            tenant: fixture.tenant_id.clone(),
            org: fixture.org,
            book: fixture.book.to_string(),
            book_id: fixture.book,
            cash: fixture.cash.to_string(),
            cash_id: fixture.cash,
            payable: fixture.payable.to_string(),
            payable_id: fixture.payable,
            revenue: fixture.revenue.to_string(),
            revenue_id: fixture.revenue,
        }
    }
}

struct Case {
    id: &'static str,
    name: &'static str,
    sql: String,
    isolation_sql: String,
}

fn list_cases(a: &Ids, b: &Ids) -> Vec<Case> {
    let org = format!(
        r#"e."OrganisationId" = '{tenant}'::uuid"#,
        tenant = a.tenant
    );
    let b_org = format!(
        r#"e."OrganisationId" = '{tenant}'::uuid"#,
        tenant = b.tenant
    );
    let a_book = a.book.as_str();
    let book_filter = format!(r#"AND e."BookId" = ANY(ARRAY['{a_book}']::uuid[])"#);
    let account_code_filter = r#"AND EXISTS (SELECT 1 FROM "JournalLines" fl JOIN "Accounts" fa ON fa."Id" = fl."AccountId" WHERE fl."JournalEntryId" = e."Id" AND fa."Code" = ANY(ARRAY['1000']::text[]))"#;
    let date_filter = r#"AND e."EntryDate" >= '2026-06-01T00:00:00.0000000Z'::timestamptz AND e."EntryDate" <= '2026-06-30T23:59:59.0000000Z'::timestamptz"#;
    let sequence_filter = r#"AND e."SequenceNumber" >= 10 AND e."SequenceNumber" <= 200"#;
    let reversal_filter = r#"AND e."IsReversal" = true"#;
    let metadata_filter = r#"AND e."Metadata" ? 'note' AND e."Metadata"->>'note' = 'ok'"#;

    vec![
        Case {
            id: "T-EXPLAIN-001",
            name: "list_journal_entries_book_ids",
            sql: list_sql(&org, &book_filter),
            isolation_sql: list_count_sql(&b_org, a_book, &book_filter),
        },
        Case {
            id: "T-EXPLAIN-002",
            name: "list_journal_entries_account_codes",
            sql: list_sql(&org, account_code_filter),
            isolation_sql: list_count_sql(&b_org, a_book, account_code_filter),
        },
        Case {
            id: "T-EXPLAIN-003",
            name: "list_journal_entries_date_range",
            sql: list_sql(&org, date_filter),
            isolation_sql: list_count_sql(&b_org, a_book, date_filter),
        },
        Case {
            id: "T-EXPLAIN-004",
            name: "list_journal_entries_sequence_range",
            sql: list_sql(&org, sequence_filter),
            isolation_sql: list_count_sql(&b_org, a_book, sequence_filter),
        },
        Case {
            id: "T-EXPLAIN-005",
            name: "list_journal_entries_reversal",
            sql: list_sql(&org, reversal_filter),
            isolation_sql: list_count_sql(&b_org, a_book, reversal_filter),
        },
        Case {
            id: "T-EXPLAIN-006",
            name: "list_journal_entries_metadata",
            sql: list_sql(&org, metadata_filter),
            isolation_sql: list_count_sql(&b_org, a_book, metadata_filter),
        },
    ]
}

fn list_sql(org: &str, extra: &str) -> String {
    format!(
        "{select} AND {org} {extra} ORDER BY e.\"SequenceNumber\" DESC LIMIT 51",
        select = entry_select()
    )
}

fn list_count_sql(org: &str, book: &str, extra: &str) -> String {
    format!(
        r#"SELECT count(*) FROM finance."JournalEntries" e WHERE {org} AND e."BookId" = '{book}'::uuid {extra}"#,
    )
}

fn entry_select() -> &'static str {
    r#"SELECT e."Id"::text, e."SequenceNumber", e."Reference", e."Description",
       e."PreviousHash", e."Source", e."SignatureVersion", e."OrganisationId"::text,
       e."BookId"::text, e."KeyId", e."CreatedByUserId", e."CreatedByUserName",
       e."ApprovedByUserId", (extract(epoch from e."ApprovedAt")*1000000)::bigint,
       e."ReversedEntryId"::text, e."ReversalReason", e."CorrelationId", e."RequestIp",
       e."UserAgent", (extract(epoch from e."EntryDate")*1000000)::bigint,
       (extract(epoch from e."CreatedAt")*1000000)::bigint, e."Metadata"::text, e."Hash",
       e."IsReversal"
       FROM finance."JournalEntries" e WHERE 1=1"#
}

fn general_ledger_sql(a: &Ids) -> String {
    format!(
        r#"SELECT e."Id"::text, e."SequenceNumber",
                  (extract(epoch from e."EntryDate")*1000000)::bigint, e."Reference",
                  e."Description", l."AccountId"::text, l."Amount"::text, l."EntryType",
                  l."Currency", l."BalanceBefore"::text, l."BalanceAfter"::text
           FROM finance."JournalLines" l
           JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
           WHERE l."AccountId" = '{cash}'::uuid
             AND e."OrganisationId" IS NOT DISTINCT FROM '{tenant}'::uuid
             AND e."BookId" = '{book}'::uuid
             AND e."SequenceNumber" >= 1
             AND e."SequenceNumber" <= 300
           ORDER BY e."SequenceNumber", l."Id""#,
        cash = a.cash,
        tenant = a.tenant,
        book = a.book
    )
}

fn trial_balance_sql(a: &Ids, book: Option<&str>, period: Option<(&str, &str)>) -> String {
    let book = match book {
        Some(book) => format!("'{book}'::uuid"),
        None => "NULL::uuid".to_owned(),
    };
    let (start, end) = match period {
        Some((start, end)) => (
            format!("'{start}'::timestamptz"),
            format!("'{end}'::timestamptz"),
        ),
        None => (
            "NULL::timestamptz".to_owned(),
            "NULL::timestamptz".to_owned(),
        ),
    };
    let aggregate = |entry_type: &str| {
        format!(
            r#"COALESCE((SELECT SUM(l."Amount")
                       FROM finance."JournalLines" l
                       JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
                       WHERE l."AccountId" = a."Id" AND l."EntryType" = '{entry_type}'
                         AND e."OrganisationId" IS NOT DISTINCT FROM '{tenant}'::uuid
                         AND ({book} IS NULL OR e."BookId" = {book})
                         AND ({start} IS NULL OR (e."EntryDate" >= {start} AND e."EntryDate" < {end}))), 0)::text"#,
            tenant = a.tenant
        )
    };
    format!(
        r#"SELECT a."Id"::text AS account_id, a."Code", a."Name", a."Type",
                  {debit}, {credit}
           FROM finance."Accounts" a
           WHERE (a."OrganisationId" IS NOT DISTINCT FROM '{tenant}'::uuid OR a."IsSystem")
           ORDER BY a."Code""#,
        debit = aggregate("Debit"),
        credit = aggregate("Credit"),
        tenant = a.tenant
    )
}

fn deltas_sql(a: &Ids) -> String {
    format!(
        r#"SELECT e."SequenceNumber", l."Amount"::text, l."EntryType"
           FROM finance."JournalLines" l
           JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
           WHERE l."AccountId" = '{cash}'::uuid
             AND e."OrganisationId" = '{tenant}'::uuid
             AND e."BookId" = '{book}'::uuid
             AND e."SequenceNumber" > 0
             AND e."SequenceNumber" <= 300
           ORDER BY e."SequenceNumber", l."Id""#,
        cash = a.cash,
        tenant = a.tenant,
        book = a.book
    )
}

fn latest_snapshot_sql(a: &Ids) -> String {
    format!(
        r#"SELECT s."ThroughSequenceNumber", s."NetDebitPositive"::text
           FROM finance."BalanceSnapshots" s
           WHERE COALESCE(s."OrganisationId", '00000000-0000-0000-0000-000000000000'::uuid)
                 = COALESCE('{tenant}'::uuid, '00000000-0000-0000-0000-000000000000'::uuid)
             AND s."BookId" = '{book}'::uuid
             AND s."AccountId" = '{cash}'::uuid
             AND s."ThroughSequenceNumber" <= 300
           ORDER BY s."ThroughSequenceNumber" DESC LIMIT 1"#,
        tenant = a.tenant,
        book = a.book,
        cash = a.cash
    )
}

async fn explain(pool: &PgPool, sql: &str) -> Value {
    sqlx::query_scalar::<_, Value>(&format!("EXPLAIN (FORMAT JSON) {sql}"))
        .fetch_one(pool)
        .await
        .expect("explain")
}

fn assert_index_plan(id: &str, name: &str, plan: &Value) {
    let mut nodes = Vec::new();
    walk_plan(plan, &mut nodes);

    let types: Vec<String> = nodes.iter().map(|(node, _)| node.clone()).collect();
    eprintln!("{id} {name} plan nodes: {types:?}");

    assert!(
        nodes
            .iter()
            .any(|(node, _)| INDEX_NODES.contains(&node.as_str())),
        "{id} {name}: no index node in plan: {types:?}"
    );
    for (node, relation) in &nodes {
        if node == "Seq Scan" {
            if let Some(relation) = relation {
                assert!(
                    !LARGE_TABLES.contains(&relation.as_str()),
                    "{id} {name}: sequential scan on large table {relation}"
                );
            }
        }
    }
}

fn walk_plan(plan: &Value, nodes: &mut Vec<(String, Option<String>)>) {
    let root = plan
        .as_array()
        .and_then(|entries| entries.first())
        .and_then(|entry| entry.get("Plan"))
        .or_else(|| plan.get("Plan"))
        .unwrap_or(plan);
    walk_node(root, nodes);
}

fn walk_node(node: &Value, nodes: &mut Vec<(String, Option<String>)>) {
    let Some(object) = node.as_object() else {
        return;
    };
    let node_type = object
        .get("Node Type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let relation = object
        .get("Relation Name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    nodes.push((node_type, relation));
    if let Some(children) = object.get("Plans").and_then(Value::as_array) {
        for child in children {
            walk_node(child, nodes);
        }
    }
}

fn write_plan(name: &str, plan: &Value) {
    let dir = evidence_dir();
    std::fs::create_dir_all(&dir).expect("create evidence dir");
    let path = dir.join(format!("{name}.json"));
    std::fs::write(
        &path,
        format!(
            "{}\n",
            serde_json::to_string_pretty(plan).expect("pretty plan")
        ),
    )
    .expect("write plan");
    eprintln!("wrote {}", path.display());
}

fn evidence_dir() -> PathBuf {
    // A test run must not dirty the repository. By default the plans go to a
    // temporary directory; refreshing the committed evidence is explicit:
    //   KOLO_EXPLAIN_EVIDENCE_DIR=docs/evidence/explain cargo test ...
    if let Ok(dir) = std::env::var("KOLO_EXPLAIN_EVIDENCE_DIR") {
        return PathBuf::from(dir);
    }
    std::env::temp_dir().join("kolo-explain-evidence")
}

async fn count(pool: &PgPool, sql: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn ensure_noise(pool: &PgPool) {
    let total = count(pool, r#"SELECT count(*) FROM finance."JournalEntries""#).await;
    if total >= NOISE_THRESHOLD {
        eprintln!("noise skipped: {total} journal entries already present");
        return;
    }
    let noise = TenantFixture::seed(pool).await;
    seed_entries(pool, &noise, NOISE_ENTRIES, "2026-05-01", "noise", false).await;
    eprintln!("seeded {NOISE_ENTRIES} noise entries for planner selectivity");
}

async fn analyze(pool: &PgPool) {
    sqlx::raw_sql(
        r#"ANALYZE finance."JournalEntries";
           ANALYZE finance."JournalLines";
           ANALYZE finance."Accounts";
           ANALYZE finance."Books";
           ANALYZE finance."BalanceSnapshots""#,
    )
    .execute(pool)
    .await
    .expect("analyze");
}

/// Eight random hex characters from Postgres, so repeated runs never collide.
/// Deriving the prefix from a UUIDv7 timestamp is wrong: the first 32 bits are
/// constant for weeks and consecutive calls can share a counter.
async fn random_prefix(pool: &PgPool) -> String {
    let id: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
        .fetch_one(pool)
        .await
        .expect("random prefix");
    id[..8].to_owned()
}

async fn seed_entries(
    pool: &PgPool,
    fixture: &TenantFixture,
    count: i64,
    date: &str,
    note: &str,
    with_reversals: bool,
) {
    let entry_prefix = random_prefix(pool).await;
    let debit_prefix = random_prefix(pool).await;
    let credit_prefix = random_prefix(pool).await;
    let tenant = &fixture.tenant_id;
    let book = fixture.book.to_string();
    let cash = fixture.cash.to_string();
    let payable = fixture.payable.to_string();
    let reversal = if with_reversals {
        "(g % 50 = 0)"
    } else {
        "false"
    };
    let sql = format!(
        r#"
INSERT INTO finance."JournalEntries"
 ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash",
  "IsReversal","BookId","Source","CreatedByUserId","Metadata","CreatedAt","OrganisationId")
SELECT ('{entry_prefix}-0000-7000-8000-'||lpad(g::text,12,'0'))::uuid,
       '{date}'::timestamptz, '{entry_prefix}-'||g, 'entry '||g, g, 'GENESIS',
       repeat('a',64), {reversal}, '{book}'::uuid, 'api', 'harness',
       jsonb_build_object('note', '{note}'), '{date}'::timestamptz, '{tenant}'::uuid
FROM generate_series(1,{count}) g;

INSERT INTO finance."JournalLines"
 ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency",
  "BalanceBefore","BalanceAfter","CreatedByUserId")
SELECT ('{debit_prefix}-0000-7000-8000-'||lpad((g*2)::text,12,'0'))::uuid,
       ('{entry_prefix}-0000-7000-8000-'||lpad(g::text,12,'0'))::uuid,
       '{cash}'::uuid, 10.00, 'Debit', 'NGN', 0, 10, 'harness'
FROM generate_series(1,{count}) g
UNION ALL
SELECT ('{credit_prefix}-0000-7000-8000-'||lpad((g*2)::text,12,'0'))::uuid,
       ('{entry_prefix}-0000-7000-8000-'||lpad(g::text,12,'0'))::uuid,
       '{payable}'::uuid, 10.00, 'Credit', 'NGN', 0, 10, 'harness'
FROM generate_series(1,{count}) g;
"#
    );
    sqlx::raw_sql(&sql)
        .execute(pool)
        .await
        .expect("seed entries");
}

async fn seed_snapshots(pool: &PgPool, fixture: &TenantFixture, count: i64) {
    let sql = format!(
        r#"INSERT INTO finance."BalanceSnapshots"
             ("OrganisationId","BookId","AccountId","ThroughSequenceNumber",
              "NetDebitPositive","ChainHash")
           SELECT '{tenant}'::uuid, '{book}'::uuid, '{cash}'::uuid, g, 0, repeat('a',64)
           FROM generate_series(1,{count}) g
           ON CONFLICT DO NOTHING"#,
        tenant = fixture.tenant_id,
        book = fixture.book,
        cash = fixture.cash,
    );
    sqlx::raw_sql(&sql)
        .execute(pool)
        .await
        .expect("seed snapshots");
}

// ===========================================================================
// T-EXP-001 / ACW3.6 — million-row EXPLAIN proof (FR-W3-06)
// ===========================================================================
//
// The ordinary `read_predicates_use_indexes_and_are_tenant_scoped` case seeds a
// few hundred rows per tenant, which is enough to prove index reachability but
// not enough to prove the planner *keeps* choosing those indexes once the hot
// tables are large. This ignored test seeds 1,000,000 `JournalEntries` (and
// their 2,000,000 balanced `JournalLines`) under one dedicated tenant, runs the
// same eleven read predicates with `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`,
// and asserts the planner picks an index without `enable_seqscan = off`.
//
// The tenant is fixed so a rerun reuses the bulk data instead of re-seeding it;
// the normal suites never touch this tenant. `seed_million` deletes and rebuilds
// the tenant if the row counts are not exactly the expected ones, so an aborted
// run is self-healing.
//
// Run explicitly:
//
// ```bash
// KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
//   cargo test -p kolo-store-postgres --test explain_plans t_exp_001 -- --ignored --nocapture
// ```

const MILLION_TENANT: &str = "11111111-1111-7111-8111-111111111111";
const MILLION_BOOK: &str = "22222222-2222-7222-8222-222222222222";
const MILLION_RECON_BOOK: &str = "66666666-6666-7666-8666-666666666666";
const MILLION_CASH: &str = "33333333-3333-7333-8333-333333333333";
const MILLION_PAYABLE: &str = "44444444-4444-7444-8444-444444444444";
const MILLION_REVENUE: &str = "55555555-5555-7555-8555-555555555555";
const MILLION_ENTRIES: i64 = 1_000_000;
const MILLION_SNAPSHOTS: i64 = 2_000;
/// Fixed fixture prefixes: the tenant is deleted before a rebuild, so the
/// generated UUIDs never collide with a previous run.
const MILLION_ENTRY_PREFIX: &str = "a1b2c3d4";
const MILLION_DEBIT_PREFIX: &str = "b2c3d4e5";
const MILLION_CREDIT_PREFIX: &str = "c3d4e5f6";

struct SeedReport {
    entries: i64,
    lines: i64,
    seed_ms: u64,
    reused: bool,
}

#[tokio::test]
#[ignore = "seeds 1,000,000 journal entries; run explicitly with --ignored"]
async fn t_exp_001_million_row_predicates_use_indexes() {
    let _guard = serial().await;
    let Some(url) = test_db_url() else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let store = support::connect_with_timeout(&url, support::stress_config()).await;
    let pool = store.pool();

    let tenant = million_fixture();
    let seed = seed_million(&url, &tenant, pool).await;
    let analyze_ms = analyze_million(pool).await;

    let tenant_b = TenantFixture::seed(pool).await;
    let a = Ids::of(&tenant);
    let b = Ids::of(&tenant_b);
    let recon = MILLION_RECON_BOOK.to_owned();

    // The container storage is SSD; PostgreSQL's spinning-disk default
    // `random_page_cost = 4` overprices the index path and makes a 20 s
    // sequential scan look cheaper than a 26 ms index scan. 1.1 is the usual
    // SSD setting. Sequential scans remain allowed: `enable_seqscan` is on.
    let mut plan_conn = PgConnection::connect(&url)
        .await
        .expect("connect for million-row plans");
    sqlx::raw_sql(
        "SET search_path TO finance, public; \
         SET random_page_cost = 1.1; \
         SET enable_seqscan = on; \
         SET statement_timeout = 0",
    )
    .execute(&mut plan_conn)
    .await
    .expect("plan session settings");
    let enable_seqscan: String = sqlx::query_scalar("SHOW enable_seqscan")
        .fetch_one(&mut plan_conn)
        .await
        .expect("show enable_seqscan");
    let random_page_cost: String = sqlx::query_scalar("SHOW random_page_cost")
        .fetch_one(&mut plan_conn)
        .await
        .expect("show random_page_cost");
    assert_eq!(
        enable_seqscan.to_ascii_lowercase(),
        "on",
        "T-EXP-001 must prove the planner chooses indexes on its own"
    );

    let mut predicates = Vec::new();
    for case in &list_cases(&a, &b) {
        let plan = explain_analyze(&mut plan_conn, &case.sql).await;
        let leaked = count_on(&mut plan_conn, &case.isolation_sql).await;
        predicates.push(PredicateResult::new(
            case.id,
            case.name,
            plan_summary(&plan),
            leaked,
            plan_failure(case.id, case.name, &plan),
        ));
    }

    let general_ledger = general_ledger_sql(&a);
    let plan = explain_analyze(&mut plan_conn, &general_ledger).await;
    let leaked = count_on(
        &mut plan_conn,
        &format!(
            r#"SELECT count(*) FROM finance."JournalLines" l
               JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
               WHERE l."AccountId" = '{cash}'::uuid
                 AND e."OrganisationId" = '{tenant_b}'::uuid"#,
            cash = a.cash,
            tenant_b = b.tenant
        ),
    )
    .await;
    predicates.push(PredicateResult::new(
        "T-EXPLAIN-007",
        "general_ledger",
        plan_summary(&plan),
        leaked,
        plan_failure("T-EXPLAIN-007", "general_ledger", &plan),
    ));

    let trial_balance = trial_balance_sql(&a, Some(&a.book), Some(("2026-06-01", "2026-07-01")));
    let plan = explain_analyze(&mut plan_conn, &trial_balance).await;
    let leaked = count_on(
        &mut plan_conn,
        &format!(
            r#"SELECT count(*) FROM ({body}) q
               WHERE q.account_id IN ('{cash}','{payable}','{revenue}')"#,
            body = trial_balance_sql(&b, Some(&a.book), Some(("2026-06-01", "2026-07-01"))),
            cash = a.cash,
            payable = a.payable,
            revenue = a.revenue
        ),
    )
    .await;
    predicates.push(PredicateResult::new(
        "T-EXPLAIN-008",
        "trial_balance",
        plan_summary(&plan),
        leaked,
        plan_failure("T-EXPLAIN-008", "trial_balance", &plan),
    ));

    let deltas = deltas_sql(&a);
    let plan = explain_analyze(&mut plan_conn, &deltas).await;
    let leaked = count_on(
        &mut plan_conn,
        &format!(
            r#"SELECT count(*) FROM finance."JournalLines" l
               JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
               WHERE l."AccountId" = '{cash}'::uuid
                 AND e."OrganisationId" = '{tenant_b}'::uuid"#,
            cash = a.cash,
            tenant_b = b.tenant
        ),
    )
    .await;
    predicates.push(PredicateResult::new(
        "T-EXPLAIN-009",
        "accounts_get_balance",
        plan_summary(&plan),
        leaked,
        plan_failure("T-EXPLAIN-009", "accounts_get_balance", &plan),
    ));

    let snapshot = latest_snapshot_sql(&a);
    let plan = explain_analyze(&mut plan_conn, &snapshot).await;
    let leaked = count_on(
        &mut plan_conn,
        &format!(
            r#"SELECT count(*) FROM finance."BalanceSnapshots" s
               WHERE s."OrganisationId" = '{tenant_b}'::uuid
                 AND s."BookId" = '{book}'::uuid
                 AND s."AccountId" = '{cash}'::uuid"#,
            tenant_b = b.tenant,
            book = a.book,
            cash = a.cash
        ),
    )
    .await;
    predicates.push(PredicateResult::new(
        "T-EXPLAIN-010",
        "accounts_get_balance_snapshot",
        plan_summary(&plan),
        leaked,
        plan_failure("T-EXPLAIN-010", "accounts_get_balance_snapshot", &plan),
    ));

    let source_plan =
        explain_analyze(&mut plan_conn, &trial_balance_sql(&a, Some(&a.book), None)).await;
    let target_plan =
        explain_analyze(&mut plan_conn, &trial_balance_sql(&a, Some(&recon), None)).await;
    let reconcile_failure = plan_failure("T-EXPLAIN-011", "books_reconcile(source)", &source_plan)
        .or_else(|| plan_failure("T-EXPLAIN-011", "books_reconcile(target)", &target_plan));
    let leaked = count_on(
        &mut plan_conn,
        &format!(
            r#"SELECT count(*) FROM ({body}) q
               WHERE q.account_id IN ('{cash}','{payable}','{revenue}')"#,
            body = trial_balance_sql(&b, Some(&a.book), None),
            cash = a.cash,
            payable = a.payable,
            revenue = a.revenue
        ),
    )
    .await;
    predicates.push(PredicateResult::new(
        "T-EXPLAIN-011",
        "books_reconcile",
        json!({
            "source": plan_summary(&source_plan),
            "target": plan_summary(&target_plan),
        }),
        leaked,
        reconcile_failure,
    ));

    let passed = predicates
        .iter()
        .all(|predicate| predicate.failure.is_none());
    let utc = utc_stamp(pool).await;
    let artifact = json!({
        "test": "T-EXP-001",
        "acceptance": "ACW3.6",
        "requirement": "FR-W3-06",
        "generated_at_utc": utc,
        "build_sha": build_sha(),
        "database": {
            "server_version": server_version(pool).await,
            "enable_seqscan": enable_seqscan,
            "random_page_cost": random_page_cost,
        },
        "tenant_id": a.tenant,
        "rows_expected": MILLION_ENTRIES,
        "rows_seeded": seed.entries,
        "lines_seeded": seed.lines,
        "seed_reused": seed.reused,
        "seed_duration_ms": seed.seed_ms,
        "analyze_duration_ms": analyze_ms,
        "post_seed_maintenance": "VACUUM (ANALYZE)",
        "passed": passed,
        "predicates": predicates.iter().map(PredicateResult::as_json).collect::<Vec<_>>(),
        "findings": findings(&predicates),
    });
    let path = write_million_evidence(&utc, &artifact);
    eprintln!(
        "T-EXP-001: {} predicates, passed={passed}, evidence={}",
        predicates.len(),
        path.display()
    );
    for predicate in &predicates {
        let state = if predicate.failure.is_some() {
            "FAIL"
        } else {
            "ok"
        };
        eprintln!(
            "{} {:>22} [{state}] indexes={:?}",
            predicate.id,
            predicate.name,
            predicate.index_names()
        );
    }

    assert_eq!(seed.entries, MILLION_ENTRIES, "T-EXP-001 row count");
    assert_eq!(seed.lines, MILLION_ENTRIES * 2, "T-EXP-001 line count");
    assert!(
        passed,
        "T-EXP-001 failing predicates: {:?}",
        predicates
            .iter()
            .filter_map(|predicate| predicate.failure.clone())
            .collect::<Vec<_>>()
    );
}

fn million_fixture() -> TenantFixture {
    TenantFixture {
        tenant_id: MILLION_TENANT.to_owned(),
        org: Some(support::id(MILLION_TENANT)),
        book_id: MILLION_BOOK.to_owned(),
        book: support::id(MILLION_BOOK),
        cash_id: MILLION_CASH.to_owned(),
        cash: support::id(MILLION_CASH),
        revenue_id: MILLION_REVENUE.to_owned(),
        revenue: support::id(MILLION_REVENUE),
        payable_id: MILLION_PAYABLE.to_owned(),
        payable: support::id(MILLION_PAYABLE),
    }
}

async fn seed_million(url: &str, fixture: &TenantFixture, pool: &PgPool) -> SeedReport {
    let mut conn = PgConnection::connect(url)
        .await
        .expect("connect for million-row seed");
    // Skip the append-only and balance triggers for fixture load; the rows are
    // balanced by construction and this connection is never used for reads.
    sqlx::raw_sql(
        "SET session_replication_role = replica; \
         SET synchronous_commit = off; \
         SET statement_timeout = 0",
    )
    .execute(&mut conn)
    .await
    .expect("seed session settings");

    let existing_entries = count_tenant_entries(&mut conn, &fixture.tenant_id).await;
    let existing_lines = count_tenant_lines(&mut conn, &fixture.tenant_id).await;
    let complete = existing_entries == MILLION_ENTRIES && existing_lines == MILLION_ENTRIES * 2;

    let seed_ms = if complete {
        eprintln!("T-EXP-001: reusing {existing_entries} bulk entries for the dedicated tenant");
        0
    } else {
        delete_million_rows(&mut conn, &fixture.tenant_id).await;
        insert_million_rows(&mut conn, fixture).await
    };
    ensure_million_snapshots(&mut conn, fixture).await;

    let entries = count_tenant_entries(pool, &fixture.tenant_id).await;
    let lines = count_tenant_lines(pool, &fixture.tenant_id).await;
    SeedReport {
        entries,
        lines,
        seed_ms,
        reused: complete,
    }
}

async fn count_tenant_entries<'e, E>(executor: E, tenant: &str) -> i64
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    sqlx::query_scalar::<_, i64>(
        r#"SELECT count(*) FROM finance."JournalEntries" WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(tenant)
    .fetch_one(executor)
    .await
    .expect("count tenant entries")
}

async fn count_tenant_lines<'e, E>(executor: E, tenant: &str) -> i64
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    sqlx::query_scalar::<_, i64>(
        r#"SELECT count(*) FROM finance."JournalLines" l
           JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
           WHERE e."OrganisationId" = $1::uuid"#,
    )
    .bind(tenant)
    .fetch_one(executor)
    .await
    .expect("count tenant lines")
}

async fn delete_million_rows(conn: &mut PgConnection, tenant: &str) {
    sqlx::raw_sql(&format!(
        r#"DELETE FROM finance."JournalLines" l USING finance."JournalEntries" e
            WHERE l."JournalEntryId" = e."Id"
              AND e."OrganisationId" = '{tenant}'::uuid;
           DELETE FROM finance."JournalLines" l
            WHERE l."AccountId" IN (
              SELECT "Id" FROM finance."Accounts" WHERE "OrganisationId" = '{tenant}'::uuid);
           DELETE FROM finance."JournalEntries" WHERE "OrganisationId" = '{tenant}'::uuid;
           DELETE FROM finance."BalanceSnapshots" WHERE "OrganisationId" = '{tenant}'::uuid;
           DELETE FROM finance."Books" WHERE "OrganisationId" = '{tenant}'::uuid;
           DELETE FROM finance."Accounts" WHERE "OrganisationId" = '{tenant}'::uuid;"#
    ))
    .execute(conn)
    .await
    .expect("delete million-row tenant");
}

async fn insert_million_rows(conn: &mut PgConnection, fixture: &TenantFixture) -> u64 {
    let started = Instant::now();
    let tenant = &fixture.tenant_id;
    let book = fixture.book.to_string();
    let cash = fixture.cash.to_string();
    let payable = fixture.payable.to_string();

    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."Books"
             ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt","CreatedByUserId")
           VALUES ('{book}'::uuid,'Main','MAIN','NGN','General','{tenant}'::uuid,true,now(),'harness'),
                  ('{recon}'::uuid,'Recon','RECON','NGN','General','{tenant}'::uuid,true,now(),'harness');

           INSERT INTO finance."Accounts"
             ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
              "AllowNegativeBalance","AllowContraNormalPosting","CreatedAt","UpdatedAt","CreatedByUserId")
           VALUES ('{cash}'::uuid,'1000','Cash','Asset','NGN','{tenant}'::uuid,false,true,true,now(),now(),'harness'),
                  ('{payable}'::uuid,'2000','Payable','Liability','NGN','{tenant}'::uuid,false,true,true,now(),now(),'harness'),
                  ('{revenue}'::uuid,'4000','Revenue','Revenue','NGN','{tenant}'::uuid,false,true,true,now(),now(),'harness');"#,
        recon = MILLION_RECON_BOOK,
        revenue = fixture.revenue,
    ))
    .execute(&mut *conn)
    .await
    .expect("insert million-row fixture");

    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."JournalEntries"
             ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash",
              "IsReversal","BookId","Source","CreatedByUserId","Metadata","CreatedAt","OrganisationId")
           SELECT ('{prefix}-0000-7000-8000-'||lpad(g::text,12,'0'))::uuid,
                  timestamptz '2026-01-01' + ((g % 365) * interval '1 day'),
                  '{prefix}-'||g, 'entry '||g, g, 'GENESIS', repeat('a',64),
                  (g % 50 = 0), '{book}'::uuid, 'api', 'harness',
                  jsonb_build_object('note', CASE WHEN g % 10 = 0 THEN 'ok' ELSE 'other' END),
                  timestamptz '2026-01-01' + ((g % 365) * interval '1 day'),
                  '{tenant}'::uuid
           FROM generate_series(1,{count}) g;

           INSERT INTO finance."JournalLines"
             ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency",
              "BalanceBefore","BalanceAfter","CreatedByUserId")
           SELECT ('{debit}-0000-7000-8000-'||lpad((g*2)::text,12,'0'))::uuid,
                  ('{prefix}-0000-7000-8000-'||lpad(g::text,12,'0'))::uuid,
                  '{cash}'::uuid, 10.00, 'Debit', 'NGN', 0, 10, 'harness'
           FROM generate_series(1,{count}) g;

           INSERT INTO finance."JournalLines"
             ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency",
              "BalanceBefore","BalanceAfter","CreatedByUserId")
           SELECT ('{credit}-0000-7000-8000-'||lpad((g*2)::text,12,'0'))::uuid,
                  ('{prefix}-0000-7000-8000-'||lpad(g::text,12,'0'))::uuid,
                  '{payable}'::uuid, 10.00, 'Credit', 'NGN', 0, 10, 'harness'
           FROM generate_series(1,{count}) g;"#,
        prefix = MILLION_ENTRY_PREFIX,
        debit = MILLION_DEBIT_PREFIX,
        credit = MILLION_CREDIT_PREFIX,
        count = MILLION_ENTRIES,
    ))
    .execute(&mut *conn)
    .await
    .expect("insert million journal entries and lines");

    started.elapsed().as_millis() as u64
}

async fn ensure_million_snapshots(conn: &mut PgConnection, fixture: &TenantFixture) {
    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."BalanceSnapshots"
             ("OrganisationId","BookId","AccountId","ThroughSequenceNumber","NetDebitPositive","ChainHash")
           SELECT '{tenant}'::uuid, '{book}'::uuid, '{cash}'::uuid, g, 0, repeat('a',64)
           FROM generate_series(1,{count}) g
           ON CONFLICT DO NOTHING"#,
        tenant = fixture.tenant_id,
        book = fixture.book,
        cash = fixture.cash,
        count = MILLION_SNAPSHOTS,
    ))
    .execute(conn)
    .await
    .expect("seed million snapshots");
}

/// A freshly bulk-loaded heap has an empty visibility map, so an index-only
/// scan still fetches every heap page and the planner (correctly) prefers a
/// sequential scan. `VACUUM (ANALYZE)` matches the state an append-only table
/// reaches under autovacuum and is required for the index proof to mean
/// anything; it must run one statement at a time because VACUUM cannot execute
/// inside a transaction block.
async fn analyze_million(pool: &PgPool) -> u64 {
    let started = Instant::now();
    for table in [
        "JournalEntries",
        "JournalLines",
        "Accounts",
        "Books",
        "BalanceSnapshots",
    ] {
        sqlx::query(&format!(
            r#"VACUUM (ANALYZE, PARALLEL 0) finance."{table}""#
        ))
        .execute(pool)
        .await
        .unwrap_or_else(|error| panic!("vacuum analyze {table}: {error}"));
    }
    started.elapsed().as_millis() as u64
}

async fn explain_analyze<'e, E>(executor: E, sql: &str) -> Value
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    sqlx::query_scalar::<_, Value>(&format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {sql}"))
        .fetch_one(executor)
        .await
        .expect("explain analyze")
}

async fn count_on<'e, E>(executor: E, sql: &str) -> i64
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(executor)
        .await
        .expect("count")
}

struct PredicateResult {
    id: &'static str,
    name: &'static str,
    summary: Value,
    cross_tenant_rows: i64,
    failure: Option<String>,
}

impl PredicateResult {
    fn new(
        id: &'static str,
        name: &'static str,
        summary: Value,
        cross_tenant_rows: i64,
        failure: Option<String>,
    ) -> Self {
        let failure = failure.or_else(|| {
            (cross_tenant_rows != 0).then(|| {
                format!("{id} {name}: tenant B saw {cross_tenant_rows} of tenant A's rows")
            })
        });
        Self {
            id,
            name,
            summary,
            cross_tenant_rows,
            failure,
        }
    }

    fn index_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        collect_index_names(&self.summary, &mut names);
        names.sort();
        names.dedup();
        names
    }

    fn as_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "pass": self.failure.is_none(),
            "failure": self.failure,
            "cross_tenant_rows": self.cross_tenant_rows,
            "index_names": self.index_names(),
            "plan": self.summary,
        })
    }
}

fn collect_index_names(value: &Value, names: &mut Vec<String>) {
    match value {
        Value::Array(items) => {
            for item in items {
                collect_index_names(item, names);
            }
        }
        Value::Object(map) => {
            if let Some(Value::String(index)) = map.get("index_names") {
                names.push(index.clone());
            }
            if let Some(Value::Array(indexes)) = map.get("index_names") {
                for index in indexes.iter().filter_map(Value::as_str) {
                    names.push(index.to_owned());
                }
            }
            for (key, child) in map {
                if key != "index_names" {
                    collect_index_names(child, names);
                }
            }
        }
        _ => {}
    }
}

fn plan_summary(plan: &Value) -> Value {
    let root = root_plan(plan);
    let mut nodes = Vec::new();
    walk_nodes(root, &mut nodes);
    let node_types: Vec<&str> = nodes.iter().map(|node| node.node_type.as_str()).collect();
    let index_names: Vec<&str> = nodes
        .iter()
        .filter_map(|node| node.index_name.as_deref())
        .collect();
    let details: Vec<Value> = nodes
        .iter()
        .map(|node| {
            json!({
                "node": node.node_type,
                "relation": node.relation,
                "index": node.index_name,
            })
        })
        .collect();
    let entry = plan
        .as_array()
        .and_then(|entries| entries.first())
        .unwrap_or(plan);
    json!({
        "root_node": root.get("Node Type").and_then(Value::as_str),
        "nodes": node_types,
        "node_details": details,
        "index_names": index_names,
        "total_cost": root.get("Total Cost").and_then(Value::as_f64),
        "actual_total_time_ms": root.get("Actual Total Time").and_then(Value::as_f64),
        "actual_rows": root.get("Actual Rows").and_then(Value::as_u64),
        "planning_time_ms": entry.get("Planning Time").and_then(Value::as_f64),
        "execution_time_ms": entry.get("Execution Time").and_then(Value::as_f64),
    })
}

struct PlanNode {
    node_type: String,
    relation: Option<String>,
    index_name: Option<String>,
}

fn root_plan(plan: &Value) -> &Value {
    plan.as_array()
        .and_then(|entries| entries.first())
        .and_then(|entry| entry.get("Plan"))
        .or_else(|| plan.get("Plan"))
        .unwrap_or(plan)
}

fn walk_nodes(node: &Value, nodes: &mut Vec<PlanNode>) {
    let Some(object) = node.as_object() else {
        return;
    };
    nodes.push(PlanNode {
        node_type: object
            .get("Node Type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        relation: object
            .get("Relation Name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        index_name: object
            .get("Index Name")
            .and_then(Value::as_str)
            .map(str::to_owned),
    });
    if let Some(children) = object.get("Plans").and_then(Value::as_array) {
        for child in children {
            walk_nodes(child, nodes);
        }
    }
}

/// Strict form of [`assert_index_plan`] for the million-row case: a parallel
/// sequential scan is still a sequential scan, so both node names are rejected
/// on the large tables.
fn plan_failure(id: &str, name: &str, plan: &Value) -> Option<String> {
    let mut nodes = Vec::new();
    walk_nodes(root_plan(plan), &mut nodes);
    if !nodes
        .iter()
        .any(|node| INDEX_NODES.contains(&node.node_type.as_str()))
    {
        let types: Vec<&str> = nodes.iter().map(|node| node.node_type.as_str()).collect();
        return Some(format!("{id} {name}: no index node in plan: {types:?}"));
    }
    for node in &nodes {
        if matches!(node.node_type.as_str(), "Seq Scan" | "Parallel Seq Scan") {
            if let Some(relation) = &node.relation {
                if LARGE_TABLES.contains(&relation.as_str()) {
                    return Some(format!(
                        "{id} {name}: {} on large table {relation}",
                        node.node_type
                    ));
                }
            }
        }
    }
    None
}

fn findings(predicates: &[PredicateResult]) -> Vec<String> {
    predicates
        .iter()
        .filter_map(|predicate| predicate.failure.clone())
        .collect()
}

async fn server_version(pool: &PgPool) -> String {
    sqlx::query_scalar("SHOW server_version")
        .fetch_one(pool)
        .await
        .expect("server_version")
}

async fn utc_stamp(pool: &PgPool) -> String {
    sqlx::query_scalar(r#"SELECT to_char(now() AT TIME ZONE 'utc','YYYYMMDD"T"HH24MISS"Z"')"#)
        .fetch_one(pool)
        .await
        .expect("utc stamp")
}

fn build_sha() -> String {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|sha| !sha.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn write_million_evidence(utc: &str, artifact: &Value) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("docs/evidence");
    std::fs::create_dir_all(&dir).expect("create evidence dir");
    let path = dir.join(format!("explain-million-{utc}.json"));
    std::fs::write(
        &path,
        format!(
            "{}\n",
            serde_json::to_string_pretty(artifact).expect("pretty artifact")
        ),
    )
    .expect("write million evidence");
    path
}
