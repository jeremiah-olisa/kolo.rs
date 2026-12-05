//! Legacy-attribution read tenancy (C# S07/S08/S18).
//!
//! C# `JournalEntryTenantScopeExtensions.ScopeToTenant` keeps a tenant's own
//! entries plus pre-0.2.0 rows with no organisation whose legs post to an
//! account the tenant owns. A null organisation is single-tenant mode and adds
//! no predicate at all. The fixtures below post every shape into one database
//! so each assertion distinguishes "attributed" from "leaked".

use kolo_core::ports::LedgerReadStore;
use kolo_core::reads::{
    BalanceMode, BalanceQuery, BalanceReading, JournalFilter, JournalPageRequest, JournalSortField,
    SortDirection,
};
use kolo_core::LedgerId;
use kolo_store_postgres::PostgresStore;
use std::sync::atomic::{AtomicI64, Ordering};
use uuid::Uuid;

static LEGACY_SEQUENCE: AtomicI64 = AtomicI64::new(0);

/// The null-organisation journal band is global, so parallel seeds must not
/// reuse a sequence number. A time-based base keeps runs distinct.
fn legacy_sequence_base() -> i64 {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after epoch")
        .as_millis() as i64;
    millis
        .saturating_mul(1000)
        .saturating_add(LEGACY_SEQUENCE.fetch_add(10, Ordering::Relaxed))
}

struct Fixture {
    tenant_a: String,
    tenant_b: String,
    book_a: String,
    book_a2: String,
    book_b: String,
    cash_a: String,
    cash_b: String,
    entry_a: String,
    entry_b: String,
    legacy_a: String,
    legacy_b: String,
    ref_a: String,
    ref_b: String,
    ref_legacy_a: String,
    ref_legacy_b: String,
}

fn id(value: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(value).expect("valid fixture GUID")
}

#[tokio::test]
async fn t_s07b_b03_legacy_entry_visible_only_to_line_owner() {
    let Some((store, fixture)) = connect().await else {
        return;
    };
    let tenant_a = Some(id(&fixture.tenant_a));
    let tenant_b = Some(id(&fixture.tenant_b));

    let owned = store
        .get_journal_entry(tenant_a, id(&fixture.legacy_a))
        .await
        .expect("detail");
    assert_eq!(
        owned.map(|entry| entry.reference),
        Some(fixture.ref_legacy_a.clone()),
        "a legacy row is readable through the tenant that owns its legs"
    );

    let foreign = store
        .get_journal_entry(tenant_a, id(&fixture.legacy_b))
        .await
        .expect("detail");
    assert!(foreign.is_none(), "legacy B legs are not tenant A's data");

    let hidden_from_b = store
        .get_journal_entry(tenant_b, id(&fixture.legacy_a))
        .await
        .expect("detail");
    assert!(hidden_from_b.is_none());

    let reference = store
        .entry_reference(tenant_a, &fixture.ref_legacy_a)
        .await
        .expect("reference");
    assert_eq!(
        reference.map(|info| info.entry_id),
        Some(id(&fixture.legacy_a))
    );
    let foreign_reference = store
        .entry_reference(tenant_a, &fixture.ref_legacy_b)
        .await
        .expect("reference");
    assert!(foreign_reference.is_none());
}

#[tokio::test]
async fn t_s07b_b03_null_organisation_adds_no_predicate() {
    let Some((store, fixture)) = connect().await else {
        return;
    };

    for entry in [
        &fixture.entry_a,
        &fixture.entry_b,
        &fixture.legacy_a,
        &fixture.legacy_b,
    ] {
        let found = store
            .get_journal_entry(None, id(entry))
            .await
            .expect("single-tenant detail");
        assert!(
            found.is_some(),
            "a null organisation is single-tenant mode and must see every row"
        );
    }
}

#[tokio::test]
async fn t_s08_b03_legacy_counter_line_attribution() {
    let Some((store, fixture)) = connect().await else {
        return;
    };
    let tenant_a = Some(id(&fixture.tenant_a));
    let tenant_b = Some(id(&fixture.tenant_b));

    let report_a = store
        .trial_balance(tenant_a, Some(id(&fixture.book_a)), None)
        .await
        .expect("trial balance A");
    let cash_a = report_a
        .iter()
        .find(|row| row.account_id == id(&fixture.cash_a))
        .expect("cash A row");
    assert_eq!(
        cash_a.debit.format_f8(),
        "125.00000000",
        "100 posted by A plus the 25 legacy posting whose counter-line A owns"
    );

    let report_b = store
        .trial_balance(tenant_b, Some(id(&fixture.book_b)), None)
        .await
        .expect("trial balance B");
    let cash_b = report_b
        .iter()
        .find(|row| row.account_id == id(&fixture.cash_b))
        .expect("cash B row");
    assert_eq!(cash_b.debit.format_f8(), "240.00000000");

    let ledger_a = store
        .general_ledger(
            tenant_a,
            id(&fixture.cash_a),
            Some(id(&fixture.book_a)),
            None,
            None,
        )
        .await
        .expect("general ledger A");
    let references: Vec<&str> = ledger_a.iter().map(|row| row.reference.as_str()).collect();
    assert_eq!(
        references,
        vec![fixture.ref_a.as_str(), fixture.ref_legacy_a.as_str()]
    );

    let ledger_b = store
        .general_ledger(
            tenant_b,
            id(&fixture.cash_b),
            Some(id(&fixture.book_b)),
            None,
            None,
        )
        .await
        .expect("general ledger B");
    let references: Vec<&str> = ledger_b.iter().map(|row| row.reference.as_str()).collect();
    assert_eq!(
        references,
        vec![fixture.ref_b.as_str(), fixture.ref_legacy_b.as_str()]
    );
}

#[tokio::test]
async fn t_s08_b04_system_only_entry_excluded_from_every_tenant() {
    let Some((store, fixture)) = connect().await else {
        return;
    };
    for tenant in [&fixture.tenant_a, &fixture.tenant_b] {
        let page = store
            .list_journal_entries(JournalPageRequest {
                filter: JournalFilter {
                    organisation_id: Some(id(tenant)),
                    ..JournalFilter::default()
                },
                sort: JournalSortField::SequenceNumber,
                direction: SortDirection::Ascending,
                page_size: 50,
                reference_cursor: None,
            })
            .await
            .expect("list entries");
        assert!(
            page.items
                .iter()
                .all(|entry| entry.reference != fixture.ref_system_only()),
            "an entry touching only system accounts belongs to no tenant"
        );
    }
}

#[tokio::test]
async fn t_s18_b02_null_book_matches_aggregate_including_legacy() {
    let Some((store, fixture)) = connect().await else {
        return;
    };
    let tenant_a = Some(id(&fixture.tenant_a));

    let aggregate = store
        .read_balance(BalanceQuery {
            organisation_id: tenant_a,
            book_id: None,
            account_id: id(&fixture.cash_a),
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await
        .expect("aggregate balance");
    let book_a = read_book_balance(&store, tenant_a, &fixture.book_a, &fixture.cash_a).await;
    let book_a2 = read_book_balance(&store, tenant_a, &fixture.book_a2, &fixture.cash_a).await;

    assert_eq!(
        aggregate.natural_balance.format_f8(),
        "165.00000000",
        "the null-book aggregate spans both books and the attributed legacy row"
    );
    assert_eq!(book_a.natural_balance.format_f8(), "125.00000000");
    assert_eq!(book_a2.natural_balance.format_f8(), "40.00000000");
}

async fn read_book_balance(
    store: &PostgresStore,
    organisation_id: Option<LedgerId>,
    book_id: &str,
    account_id: &str,
) -> BalanceReading {
    store
        .read_balance(BalanceQuery {
            organisation_id,
            book_id: Some(id(book_id)),
            account_id: id(account_id),
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await
        .expect("book balance")
}

impl Fixture {
    fn ref_system_only(&self) -> String {
        format!("SYSTEM-ONLY-{}", self.legacy_a)
    }
}

async fn connect() -> Option<(PostgresStore, Fixture)> {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return None;
    };
    let store = PostgresStore::connect(&url, "finance")
        .await
        .expect("connect");
    let fixture = seed(store.pool()).await;
    Some((store, fixture))
}

async fn seed(pool: &sqlx::PgPool) -> Fixture {
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    let book_a = Uuid::now_v7().to_string();
    let book_a2 = Uuid::now_v7().to_string();
    let book_b = Uuid::now_v7().to_string();
    let cash_a = Uuid::now_v7().to_string();
    let revenue_a = Uuid::now_v7().to_string();
    let cash_b = Uuid::now_v7().to_string();
    let revenue_b = Uuid::now_v7().to_string();
    let sys_cash = Uuid::now_v7().to_string();
    let sys_payable = Uuid::now_v7().to_string();
    let entry_a = Uuid::now_v7().to_string();
    let entry_a2 = Uuid::now_v7().to_string();
    let entry_b = Uuid::now_v7().to_string();
    let legacy_a = Uuid::now_v7().to_string();
    let legacy_b = Uuid::now_v7().to_string();
    let legacy_sys = Uuid::now_v7().to_string();

    let suffix = &entry_a;
    let ref_a = format!("A-1-{suffix}");
    let ref_a2 = format!("A-2-{suffix}");
    let ref_b = format!("B-1-{suffix}");
    let ref_legacy_a = format!("LEGACY-A-{suffix}");
    let ref_legacy_b = format!("LEGACY-B-{suffix}");
    let ref_sys = format!("SYSTEM-ONLY-{legacy_a}");
    let legacy_sequence = legacy_sequence_base();
    let seq_a = legacy_sequence;
    let seq_b = legacy_sequence + 1;
    let seq_sys = legacy_sequence + 2;

    let sql = format!(
        r#"
INSERT INTO finance."Books" ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt")
VALUES
 ('{book_a}','Book A','BA-{book_a}','NGN','General','{tenant_a}',true,now()),
 ('{book_a2}','Book A2','BA2-{book_a2}','NGN','General','{tenant_a}',true,now()),
 ('{book_b}','Book B','BB-{book_b}','NGN','General','{tenant_b}',true,now());
INSERT INTO finance."Accounts" ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem","AllowNegativeBalance","CreatedAt","UpdatedAt")
VALUES
 ('{cash_a}','1000-{cash_a}','Cash A','Asset','NGN','{tenant_a}',false,false,now(),now()),
 ('{revenue_a}','4000-{revenue_a}','Revenue A','Revenue','NGN','{tenant_a}',false,false,now(),now()),
 ('{cash_b}','1000-{cash_b}','Cash B','Asset','NGN','{tenant_b}',false,false,now(),now()),
 ('{revenue_b}','4000-{revenue_b}','Revenue B','Revenue','NGN','{tenant_b}',false,false,now(),now()),
 ('{sys_cash}','9999-{sys_cash}','System Cash','Asset','NGN',NULL,true,false,now(),now()),
 ('{sys_payable}','9998-{sys_payable}','System Payable','Liability','NGN',NULL,true,false,now(),now());
INSERT INTO finance."JournalEntries"
 ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash","SignatureVersion","IsReversal","BookId","Source","CreatedByUserId","CreatedAt","OrganisationId")
VALUES
 ('{entry_a}','2026-04-01T09:00:00Z','{ref_a}','tenant A',1,'GENESIS',repeat('a',64),'HMAC-SHA256-v3',false,'{book_a}','API','u1',now(),'{tenant_a}'),
 ('{entry_a2}','2026-04-02T09:00:00Z','{ref_a2}','tenant A second book',2,repeat('a',64),repeat('b',64),'HMAC-SHA256-v3',false,'{book_a2}','API','u1',now(),'{tenant_a}'),
 ('{entry_b}','2026-04-03T09:00:00Z','{ref_b}','tenant B',1,'GENESIS',repeat('c',64),'HMAC-SHA256-v3',false,'{book_b}','API','u1',now(),'{tenant_b}'),
 ('{legacy_a}','2026-04-04T09:00:00Z','{ref_legacy_a}','legacy owned by A',{seq_a},repeat('d',64),repeat('e',64),'HMAC-SHA256-v3',false,'{book_a}','API','u1',now(),NULL),
 ('{legacy_b}','2026-04-05T09:00:00Z','{ref_legacy_b}','legacy owned by B',{seq_b},repeat('e',64),repeat('f',64),'HMAC-SHA256-v3',false,'{book_b}','API','u1',now(),NULL),
 ('{legacy_sys}','2026-04-06T09:00:00Z','{ref_sys}','system only',{seq_sys},repeat('f',64),repeat('0',64),'HMAC-SHA256-v3',false,'{book_a}','API','u1',now(),NULL);
INSERT INTO finance."JournalLines" ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency","CreatedByUserId","BalanceBefore","BalanceAfter")
VALUES
 (gen_random_uuid(),'{entry_a}','{cash_a}',100.00,'Debit','NGN','u1',0,100),
 (gen_random_uuid(),'{entry_a}','{revenue_a}',100.00,'Credit','NGN','u1',0,100),
 (gen_random_uuid(),'{entry_a2}','{cash_a}',40.00,'Debit','NGN','u1',100,140),
 (gen_random_uuid(),'{entry_a2}','{revenue_a}',40.00,'Credit','NGN','u1',100,140),
 (gen_random_uuid(),'{entry_b}','{cash_b}',200.00,'Debit','NGN','u1',0,200),
 (gen_random_uuid(),'{entry_b}','{revenue_b}',200.00,'Credit','NGN','u1',0,200),
 (gen_random_uuid(),'{legacy_a}','{cash_a}',25.00,'Debit','NGN','u1',140,165),
 (gen_random_uuid(),'{legacy_a}','{revenue_a}',25.00,'Credit','NGN','u1',140,165),
 (gen_random_uuid(),'{legacy_b}','{cash_b}',40.00,'Debit','NGN','u1',200,240),
 (gen_random_uuid(),'{legacy_b}','{revenue_b}',40.00,'Credit','NGN','u1',200,240),
 (gen_random_uuid(),'{legacy_sys}','{sys_cash}',100.00,'Debit','NGN','u1',0,100),
 (gen_random_uuid(),'{legacy_sys}','{sys_payable}',100.00,'Credit','NGN','u1',0,100);
"#
    );
    sqlx::raw_sql(&sql)
        .execute(pool)
        .await
        .expect("seed read-tenancy fixture");

    Fixture {
        tenant_a,
        tenant_b,
        book_a,
        book_a2,
        book_b,
        cash_a,
        cash_b,
        entry_a,
        entry_b,
        legacy_a,
        legacy_b,
        ref_a,
        ref_b,
        ref_legacy_a,
        ref_legacy_b,
    }
}
