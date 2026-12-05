#![allow(dead_code)]
//! Shared test harness for `kolo-store-postgres` integration suites.

use std::collections::BTreeMap;
use std::future::Future;
use std::process::Command;
use std::sync::{Arc, OnceLock};

use kolo_core::ports::{NewJournalEntry, NewJournalLine, PostingKind};
use kolo_core::{KoloError, LedgerId, Money, Timestamp};
use kolo_store_postgres::{PostgresConfig, PostgresStore};
use sqlx::PgPool;
use tokio::sync::Barrier;
use uuid::Uuid;

pub const TEST_KEY: &[u8] = b"kolo-integration-hmac-key-000000";

static DB_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

pub async fn serial() -> tokio::sync::MutexGuard<'static, ()> {
    DB_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

pub fn test_db_url() -> Option<String> {
    std::env::var("KOLO_TEST_DATABASE_URL").ok()
}

pub fn id(text: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(text).expect("valid fixture GUID")
}

pub fn money(text: &str) -> Money {
    text.parse().expect("decimal money")
}

pub fn new_uuid() -> String {
    Uuid::now_v7().to_string()
}

pub struct TenantFixture {
    pub tenant_id: String,
    pub org: Option<LedgerId>,
    pub book_id: String,
    pub book: LedgerId,
    pub cash_id: String,
    pub cash: LedgerId,
    pub revenue_id: String,
    pub revenue: LedgerId,
    pub payable_id: String,
    pub payable: LedgerId,
}

impl TenantFixture {
    pub async fn seed(pool: &PgPool) -> Self {
        let tenant_id = new_uuid();
        let book_id = new_uuid();
        let cash_id = new_uuid();
        let revenue_id = new_uuid();
        let payable_id = new_uuid();

        sqlx::query(
            r#"INSERT INTO finance."Books"
               ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt","CreatedByUserId")
               VALUES ($1::uuid,'Main','MAIN','NGN','General',$2::uuid,true,now(),'harness')"#,
        )
        .bind(&book_id)
        .bind(&tenant_id)
        .execute(pool)
        .await
        .expect("seed book");

        for (acc_id, code, name, acc_type) in [
            (&cash_id, "1000", "Cash", "Asset"),
            (&payable_id, "2000", "Payable", "Liability"),
            (&revenue_id, "4000", "Revenue", "Revenue"),
        ] {
            sqlx::query(
                r#"INSERT INTO finance."Accounts"
                   ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
                    "AllowNegativeBalance","AllowContraNormalPosting","CreatedAt","UpdatedAt","CreatedByUserId")
                   VALUES ($1::uuid,$2,$3,$4,'NGN',$5::uuid,false,true,true,now(),now(),'harness')"#,
            )
            .bind(acc_id)
            .bind(code)
            .bind(name)
            .bind(acc_type)
            .bind(&tenant_id)
            .execute(pool)
            .await
            .expect("seed account");
        }

        Self {
            org: Some(id(&tenant_id)),
            book: id(&book_id),
            cash: id(&cash_id),
            revenue: id(&revenue_id),
            payable: id(&payable_id),
            tenant_id,
            book_id,
            cash_id,
            revenue_id,
            payable_id,
        }
    }

    pub async fn add_book(&self, pool: &PgPool, code: &str) -> LedgerId {
        let book_id = new_uuid();
        sqlx::query(
            r#"INSERT INTO finance."Books"
               ("Id","Name","Code","DefaultCurrencyCode","Type","OrganisationId","IsActive","CreatedAt","CreatedByUserId")
               VALUES ($1::uuid,$2,$2,'NGN','General',$3::uuid,true,now(),'harness')"#,
        )
        .bind(&book_id)
        .bind(code)
        .bind(&self.tenant_id)
        .execute(pool)
        .await
        .expect("seed extra book");
        id(&book_id)
    }

    pub fn posting(&self, reference: &str, amount: &str, day: u32) -> NewJournalEntry {
        self.posting_in_book(self.book, reference, amount, day)
    }

    pub fn posting_in_book(
        &self,
        book_id: LedgerId,
        reference: &str,
        amount: &str,
        day: u32,
    ) -> NewJournalEntry {
        let mut meta = BTreeMap::new();
        meta.insert("note".to_owned(), "ok".to_owned());
        let ts = Timestamp::parse_dotnet_o(&format!("2026-06-{day:02}T10:00:00.0000000Z"))
            .expect("valid timestamp");
        NewJournalEntry {
            organisation_id: self.org,
            book_id,
            reference: reference.to_owned(),
            description: format!("entry {reference}"),
            entry_date: ts,
            created_at: ts,
            source: "api".to_owned(),
            created_by_user_id: "harness-user".to_owned(),
            created_by_user_name: Some("Harness".to_owned()),
            correlation_id: Some("corr-1".to_owned()),
            request_ip: Some("127.0.0.1".to_owned()),
            user_agent: Some("harness-agent".to_owned()),
            metadata: Some(meta),
            approved_by_user_id: None,
            approved_at: None,
            key_id: Some("dev-key".to_owned()),
            lines: vec![
                NewJournalLine {
                    account_id: self.cash,
                    is_debit: true,
                    amount: money(amount),
                    currency: "NGN".to_owned(),
                    description: Some("debit cash".to_owned()),
                    metadata_json: None,
                },
                NewJournalLine {
                    account_id: self.payable,
                    is_debit: false,
                    amount: money(amount),
                    currency: "NGN".to_owned(),
                    description: Some("credit payable".to_owned()),
                    metadata_json: None,
                },
            ],
            is_reversal: false,
            reversed_entry_id: None,
            reversal_reason: None,
            allow_system_accounts: false,
            enforce_non_negative_reversal: false,
            posting_kind: PostingKind::Standard,
            // Store-level fixtures seed unfunded debit accounts; this helper is
            // not exercising the debit-sufficiency guard.
            check_balance: false,
            book_scoped_balance_checks: true,
        }
    }
}

pub async fn barrier_run<T, F, Fut>(n: usize, make_future: F) -> Vec<T>
where
    T: Send + 'static,
    F: Fn(usize) -> Fut,
    Fut: Future<Output = T> + Send + 'static,
{
    let barrier = Arc::new(Barrier::new(n));
    let mut handles = Vec::with_capacity(n);
    for i in 0..n {
        let b = Arc::clone(&barrier);
        let fut = make_future(i);
        handles.push(tokio::spawn(async move {
            b.wait().await;
            fut.await
        }));
    }
    let mut results = Vec::with_capacity(n);
    for h in handles {
        results.push(h.await.expect("spawned task must not panic"));
    }
    results
}

pub async fn entry_counts(pool: &PgPool, tenant_id: &str) -> (i64, i64, i64) {
    let entries: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."JournalEntries" WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(tenant_id)
    .fetch_one(pool)
    .await
    .expect("count entries");
    let lines: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."JournalLines" l
           JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
           WHERE e."OrganisationId" = $1::uuid"#,
    )
    .bind(tenant_id)
    .fetch_one(pool)
    .await
    .expect("count lines");
    let max_seq: i64 = sqlx::query_scalar(
        r#"SELECT COALESCE(MAX("SequenceNumber"), 0)::bigint FROM finance."JournalEntries"
           WHERE "OrganisationId" = $1::uuid"#,
    )
    .bind(tenant_id)
    .fetch_one(pool)
    .await
    .expect("max sequence");
    (entries, lines, max_seq)
}

pub async fn assert_contiguous(pool: &PgPool, tenant_id: &str, expected_n: i64) {
    let seqs: Vec<i64> = sqlx::query_scalar(
        r#"SELECT "SequenceNumber"::bigint FROM finance."JournalEntries"
           WHERE "OrganisationId" = $1::uuid ORDER BY "SequenceNumber" ASC"#,
    )
    .bind(tenant_id)
    .fetch_all(pool)
    .await
    .expect("fetch sequences");
    let expected: Vec<i64> = (1..=expected_n).collect();
    assert_eq!(
        seqs, expected,
        "sequences must be contiguous 1..={expected_n}"
    );
}

pub async fn ensure_app_role(pool: &PgPool) -> Result<(), KoloError> {
    let setup = [
        "DO $$ BEGIN
           IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'kolo_app') THEN
             CREATE ROLE kolo_app LOGIN PASSWORD 'kolo_app_pw' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT;
           END IF;
         END $$",
        "GRANT USAGE ON SCHEMA finance TO kolo_app",
        "GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA finance TO kolo_app",
        "GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA finance TO kolo_app",
    ];
    for sql in setup {
        sqlx::query(sql)
            .execute(pool)
            .await
            .map_err(|e| KoloError::Store(format!("ensure_app_role: {e}")))?;
    }
    Ok(())
}

pub fn app_role_url(admin_url: &str) -> String {
    // Replace user:pass@ with kolo_app:kolo_app_pw@
    if let Some((scheme, rest)) = admin_url.split_once("://") {
        if let Some((_, host_part)) = rest.split_once('@') {
            return format!("{scheme}://kolo_app:kolo_app_pw@{host_part}");
        }
    }
    admin_url.to_owned()
}

pub fn run_psql_file(db_url: &str, path: &str) -> (bool, String, String) {
    if let Ok(output) = Command::new("psql")
        .arg(db_url)
        .arg("-v")
        .arg("ON_ERROR_STOP=0")
        .arg("-f")
        .arg(path)
        .output()
    {
        return (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        );
    }
    // Fallback to docker exec kolo-pg16 when host psql is absent.
    let sql = std::fs::read_to_string(path).expect("read sql script");
    let mut child = Command::new("docker")
        .args([
            "exec",
            "-i",
            "kolo-pg16",
            "psql",
            db_url,
            "-v",
            "ON_ERROR_STOP=0",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("docker exec psql");
    use std::io::Write;
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(sql.as_bytes())
        .expect("write sql");
    let output = child.wait_with_output().expect("wait psql");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Config for concurrency stress tests: they assert ordering and contiguity,
/// not request latency. The production timeouts (2 s lock, 5 s statement) are
/// correct for a service but turn host scheduling delay into a false timeout
/// when 40 writers contend in a test process.
pub fn stress_config() -> PostgresConfig {
    PostgresConfig {
        max_connections: 64,
        acquire_timeout_ms: 120_000,
        statement_timeout_ms: 600_000,
        lock_timeout_ms: 600_000,
        idle_in_transaction_timeout_ms: 300_000,
        retry_deadline_ms: 600_000,
        ..PostgresConfig::default()
    }
}

pub async fn connect_with_timeout(url: &str, cfg: PostgresConfig) -> PostgresStore {
    PostgresStore::connect_with_config(url, "finance", cfg)
        .await
        .expect("connect with config")
}
