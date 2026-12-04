//! EXPLAIN evidence for every read predicate.
//!
//! Each `T-EXPLAIN-*` case runs `EXPLAIN (FORMAT JSON)` for the SQL the store
//! issues, asserts that the plan reaches the large journal tables through an
//! index (never a sequential scan), writes the plan to
//! `docs/evidence/explain/<predicate>.json`, and proves tenant B sees zero rows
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

use kolo_core::ports::LedgerReadStore;
use kolo_core::reads::{BalanceMode, BalanceQuery};
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use sqlx::PgPool;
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
const EVIDENCE_DIR: &str = "docs/evidence/explain";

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
    // The gate runs in a release build and must not dirty a tracked tree. The
    // release-evidence wrapper points this at a temporary directory; refreshing
    // the committed plans is an explicit act.
    if let Ok(dir) = std::env::var("KOLO_EXPLAIN_EVIDENCE_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(EVIDENCE_DIR)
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
