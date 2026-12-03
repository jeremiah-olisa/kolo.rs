//! Binary composition root for the axum transport.
//!
//! This is the only place in the server crate that knows about the Postgres
//! provider. The library routes still go through the dispatcher exclusively.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use kolo_core::audit::AuditReport;
use kolo_core::ports::{
    AuditSink, HashKeyProvider, MapHashKeyProvider, StaticAuthz, StaticHashKeyProvider,
};
use kolo_core::records::AuditEvent;
use kolo_core::KoloError;
use kolo_core::{LedgerConfig, LedgerId, Principal};
use kolo_jobs::{oneshot, run_worker, Job, JobHandler, JobKind, PostgresJobQueue};
use kolo_server::{build_context, router_with_auth, AuthConfig};
use kolo_service::{default_ledger, feature_warnings, Ledger};
use kolo_store_postgres::PostgresStore;
use serde_json::{json, Value};
use tokio::net::TcpListener;

const DEFAULT_SCHEMA: &str = "finance";
const DEFAULT_BIND: &str = "127.0.0.1:8080";

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let database_url = required_env("KOLO_DATABASE_URL")?;
    let schema = env_or("KOLO_SCHEMA", DEFAULT_SCHEMA).trim().to_owned();
    let bind = env_or("KOLO_BIND", DEFAULT_BIND).trim().to_owned();
    let multi_tenant = parse_bool_env("KOLO_MULTI_TENANT", false)?;
    let organisation_id = env_or_none("KOLO_ORGANISATION_ID")
        .map(|value| parse_ledger_id(value.trim()))
        .transpose()?;
    let permissions = parse_permissions(std::env::var("KOLO_PERMISSIONS").ok());

    if multi_tenant && organisation_id.is_none() {
        eprintln!(
            "WARN KOLO_MULTI_TENANT=true but KOLO_ORGANISATION_ID is unset; \
             the scaffold principal has no organisation scope"
        );
    }

    let allow_system_account_posting = parse_bool_env("KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING", false)?;
    let include_error_details = parse_bool_env("KOLO_INCLUDE_ERROR_DETAILS", true)?;
    let require_distinct_approver = parse_bool_env("KOLO_REQUIRE_DISTINCT_APPROVER", false)?;
    let approver_permission = env_or("KOLO_APPROVER_PERMISSION", "finance.journal.post")
        .trim()
        .to_owned();
    let config = LedgerConfig {
        schema: schema.clone(),
        multi_tenant,
        allow_system_account_posting,
        include_error_details,
        require_distinct_approver,
        approver_permission,
        ..LedgerConfig::default()
    };
    config.validate()?;

    let store = PostgresStore::connect(database_url.as_str(), schema.as_str()).await?;
    let principal = Principal::new(LedgerId::ZERO, organisation_id)
        .with_permissions(permissions.iter().cloned());
    let auth = env_or_none("KOLO_AUTH_JWT_SECRET")
        .map(|secret| Arc::new(AuthConfig::hs256(secret.as_bytes())));
    // With bearer auth enabled, permissions come from the token claims. A
    // non-empty sentinel makes StaticAuthz consult the principal instead of
    // allowing every caller.
    let authz = if auth.is_some() && permissions.is_empty() {
        StaticAuthz::allow(["__token__"])
    } else if permissions.is_empty() {
        StaticAuthz::allow_all()
    } else {
        StaticAuthz::allow(permissions.iter().cloned())
    };

    let hash_keys = load_hash_key()?;
    let (_, audit_key) = hash_keys.resolve(None)?;
    let audit_sink = Arc::new(PostgresAuditSink {
        store: store.clone(),
        key: audit_key,
    });
    let reads_store = Arc::new(store.clone());
    let journal_store = Arc::new(store.clone());
    let audit_store = Arc::new(store.clone());
    let period_store = Arc::new(store.clone());
    let context = build_context(
        config,
        principal,
        Arc::new(authz),
        audit_sink,
        Arc::new(store.clone()),
        hash_keys,
    )
    .with_reads(reads_store)
    .with_journal_store(journal_store)
    .with_audit_store(audit_store)
    .with_period_store(period_store);
    let ledger = Arc::new(default_ledger(context)?);

    for warning in feature_warnings(ledger.context().config.as_ref()) {
        eprintln!("{warning}");
    }

    let jobs_enabled = parse_bool_env("KOLO_JOBS_ENABLED", true)?;
    let worker_store = Arc::new(store);
    let (jobs_shutdown, jobs_shutdown_rx) = oneshot::channel();
    if jobs_enabled {
        match PostgresJobQueue::connect(database_url.as_str()).await {
            Ok(queue) => {
                let worker_queue = Arc::new(queue);
                let worker_shutdown = jobs_shutdown_rx;
                let worker_ledger = ledger.clone();
                tokio::spawn(async move {
                    if let Err(error) = run_worker(
                        worker_queue,
                        job_handlers(worker_store, worker_ledger),
                        Duration::from_secs(2),
                        worker_shutdown,
                    )
                    .await
                    {
                        eprintln!("WARN kolo-jobs worker stopped: {error}");
                    }
                });
                eprintln!("kolo-jobs worker started (poll 2s)");
            }
            Err(error) => {
                eprintln!("WARN kolo-jobs worker disabled: {error}");
            }
        }
    }

    let app = router_with_auth(ledger.clone(), auth);
    let listener = TcpListener::bind(bind.as_str()).await?;
    eprintln!("kolo-server listening on {bind}");

    axum::serve(listener, app).await?;
    let _ = jobs_shutdown.send(());
    Ok(())
}

fn required_env(name: &str) -> Result<String, std::io::Error> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{name} is required"),
        )),
    }
}

fn env_or(name: &str, default: &str) -> String {
    env_or_none(name).unwrap_or_else(|| default.to_owned())
}

fn env_or_none(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn parse_bool_env(name: &str, default: bool) -> Result<bool, std::io::Error> {
    match std::env::var(name) {
        Ok(value) if value.trim().is_empty() => Ok(default),
        Ok(value) => parse_bool(&value).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{name} must be true/false, 1/0, yes/no or on/off; got {value:?}"),
            )
        }),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{name} could not be read: {error}"),
        )),
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_permissions(raw: Option<String>) -> Vec<String> {
    raw.as_deref()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|permission| !permission.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Parse the trusted startup organisation id.
///
/// `LedgerId::FromStr` owns the .NET Guid field layout, so this wrapper only
/// translates the parse error into a startup error. A request body can never
/// set the organisation.
fn parse_ledger_id(raw: &str) -> Result<LedgerId, std::io::Error> {
    raw.parse::<LedgerId>().map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("KOLO_ORGANISATION_ID must be a canonical GUID, got {raw:?}: {error}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_guid_into_ledger_id() {
        let id = parse_ledger_id("00112233-4455-6677-8899-aabbccddeeff")
            .expect("canonical GUID must parse");

        assert_eq!(id.to_string(), "00112233-4455-6677-8899-aabbccddeeff");
    }

    #[test]
    fn rejects_non_guid_organisation_id() {
        assert!(parse_ledger_id("not-a-guid").is_err());
    }

    #[test]
    fn parses_known_boolean_spellings() {
        assert_eq!(parse_bool("true"), Some(true));
        assert_eq!(parse_bool("YES"), Some(true));
        assert_eq!(parse_bool("0"), Some(false));
        assert_eq!(parse_bool("off"), Some(false));
        assert_eq!(parse_bool("maybe"), None);
    }

    #[test]
    fn parses_comma_separated_permissions() {
        let permissions = parse_permissions(Some(
            " finance.account.manage, finance.journal.post ,, ".to_owned(),
        ));

        assert_eq!(
            permissions,
            vec![
                "finance.account.manage".to_owned(),
                "finance.journal.post".to_owned(),
            ]
        );
    }
}

fn load_hash_key() -> Result<Arc<dyn HashKeyProvider>, Box<dyn Error>> {
    if let Some(encoded_ring) = env_or_none("KOLO_HMAC_KEY_RING") {
        let ring: std::collections::BTreeMap<String, String> = serde_json::from_str(&encoded_ring)
            .map_err(|error| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("KOLO_HMAC_KEY_RING must be a JSON object of id -> Base64: {error}"),
                )
            })?;
        let mut keys = std::collections::BTreeMap::new();
        for (id, encoded) in ring {
            let key = base64::engine::general_purpose::STANDARD
                .decode(encoded.trim())
                .map_err(|error| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("KOLO_HMAC_KEY_RING[{id}] must be valid Base64: {error}"),
                    )
                })?;
            if key.len() < 16 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("KOLO_HMAC_KEY_RING[{id}] must decode to at least 16 bytes"),
                )
                .into());
            }
            keys.insert(id, key);
        }
        return Ok(Arc::new(MapHashKeyProvider::new(
            keys,
            env_or_none("KOLO_HMAC_KEY_ID"),
        )));
    }

    let encoded = required_env("KOLO_HMAC_KEY")?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|error| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("KOLO_HMAC_KEY must be valid Base64: {error}"),
            )
        })?;
    if key.len() < 16 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "KOLO_HMAC_KEY must decode to at least 16 bytes",
        )
        .into());
    }
    Ok(Arc::new(StaticHashKeyProvider::new(
        env_or_none("KOLO_HMAC_KEY_ID"),
        key,
    )))
}

#[derive(Clone)]
struct SnapshotJobHandler {
    kind: JobKind,
    store: Arc<PostgresStore>,
}

#[async_trait::async_trait]
impl JobHandler for SnapshotJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        let payload = SnapshotPayload::parse(&job)?;
        let organisation_id = match job.tenant.as_deref() {
            Some(value) => Some(
                LedgerId::parse_dotnet_str(value)
                    .map_err(|_| KoloError::Validation("job tenant is not a GUID".to_owned()))?,
            ),
            None => None,
        };
        match self.kind {
            JobKind::SnapshotRebuild => {
                self.store
                    .build_balance_snapshot(
                        organisation_id,
                        payload.book_id,
                        payload.account_id,
                        payload.through_sequence,
                    )
                    .await?;
                Ok(())
            }
            JobKind::SnapshotVerify => {
                let ok = self
                    .store
                    .verify_balance_snapshot(
                        organisation_id,
                        payload.book_id,
                        payload.account_id,
                        payload.through_sequence,
                    )
                    .await?;
                if ok {
                    Ok(())
                } else {
                    Err(KoloError::Integrity(format!(
                        "snapshot drift for account {} at sequence {}",
                        payload.account_id, payload.through_sequence
                    )))
                }
            }
            _ => Err(KoloError::Config("not a snapshot job".to_owned())),
        }
    }
}

struct SnapshotPayload {
    book_id: LedgerId,
    account_id: LedgerId,
    through_sequence: i64,
}

impl SnapshotPayload {
    fn parse(job: &Job) -> Result<Self, KoloError> {
        let value: Value = job.payload.clone();
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| KoloError::Validation(format!("job payload missing {key}")))
        };
        Ok(Self {
            book_id: LedgerId::parse_dotnet_str(text("bookId")?)
                .map_err(|_| KoloError::Validation("job bookId is not a GUID".to_owned()))?,
            account_id: LedgerId::parse_dotnet_str(text("accountId")?)
                .map_err(|_| KoloError::Validation("job accountId is not a GUID".to_owned()))?,
            through_sequence: value
                .get("throughSequence")
                .and_then(Value::as_i64)
                .ok_or_else(|| {
                    KoloError::Validation("job payload missing throughSequence".to_owned())
                })?,
        })
    }
}

struct AuditJobHandler {
    kind: JobKind,
    ledger: Arc<Ledger>,
}

#[async_trait::async_trait]
impl JobHandler for AuditJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, _job: Job) -> Result<(), KoloError> {
        let operation = match self.kind {
            JobKind::IntegrityVerify => "audit.verify_integrity",
            JobKind::AuditChainVerify => "audit.verify_chain",
            _ => return Err(KoloError::Config("not an audit job".to_owned())),
        };
        let value = self.ledger.call(operation, json!({})).await?;
        let report: AuditReport = serde_json::from_value(value)?;
        if report.ok() {
            Ok(())
        } else {
            Err(KoloError::Integrity(format!(
                "{operation} found {} failure(s) across {} entries",
                report.failures.len(),
                report.entries_checked
            )))
        }
    }
}

struct UnwiredJobHandler {
    kind: JobKind,
}

#[async_trait::async_trait]
impl JobHandler for UnwiredJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, _job: Job) -> Result<(), KoloError> {
        Err(KoloError::Config(format!(
            "job kind {:?} has no operational handler yet",
            self.kind
        )))
    }
}

fn job_handlers(store: Arc<PostgresStore>, ledger: Arc<Ledger>) -> Vec<Arc<dyn JobHandler>> {
    let mut handlers: Vec<Arc<dyn JobHandler>> = Vec::new();
    for kind in [JobKind::SnapshotRebuild, JobKind::SnapshotVerify] {
        handlers.push(Arc::new(SnapshotJobHandler {
            kind,
            store: store.clone(),
        }));
    }
    for kind in [JobKind::IntegrityVerify, JobKind::AuditChainVerify] {
        handlers.push(Arc::new(AuditJobHandler {
            kind,
            ledger: ledger.clone(),
        }));
    }
    for kind in [JobKind::PeriodRollover, JobKind::ClosePeriod] {
        handlers.push(Arc::new(PeriodJobHandler {
            kind,
            ledger: ledger.clone(),
        }));
    }
    handlers.push(Arc::new(WebhookJobHandler));
    for kind in JobKind::ALL {
        if !matches!(
            kind,
            JobKind::SnapshotRebuild
                | JobKind::SnapshotVerify
                | JobKind::IntegrityVerify
                | JobKind::AuditChainVerify
                | JobKind::PeriodRollover
                | JobKind::ClosePeriod
                | JobKind::OutboundWebhook
        ) {
            handlers.push(Arc::new(UnwiredJobHandler { kind }));
        }
    }
    handlers
}

struct PeriodJobHandler {
    kind: JobKind,
    ledger: Arc<Ledger>,
}

#[async_trait::async_trait]
impl JobHandler for PeriodJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        match self.kind {
            JobKind::PeriodRollover => {
                let months = job
                    .payload
                    .get("monthsAhead")
                    .and_then(Value::as_u64)
                    .unwrap_or(12);
                self.ledger
                    .call("periods.ensure_future", json!({ "monthsAhead": months }))
                    .await?;
                Ok(())
            }
            JobKind::ClosePeriod => {
                let year = job
                    .payload
                    .get("year")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| KoloError::Validation("job payload missing year".to_owned()))?;
                let month = job
                    .payload
                    .get("month")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| KoloError::Validation("job payload missing month".to_owned()))?;
                self.ledger
                    .call(
                        "closing.close_period",
                        json!({ "year": year, "month": month }),
                    )
                    .await?;
                Ok(())
            }
            _ => Err(KoloError::Config("not a period job".to_owned())),
        }
    }
}

struct WebhookJobHandler;

#[async_trait::async_trait]
impl JobHandler for WebhookJobHandler {
    fn kind(&self) -> JobKind {
        JobKind::OutboundWebhook
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        let url = job
            .payload
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| KoloError::Validation("webhook payload missing url".to_owned()))?;
        let body = job.payload.get("body").cloned().unwrap_or(Value::Null);
        let response = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|error| KoloError::Config(format!("webhook client: {error}")))?
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|error| KoloError::Store(format!("webhook send: {error}")))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(KoloError::Store(format!(
                "webhook {url} returned HTTP {}",
                response.status()
            )))
        }
    }
}

struct PostgresAuditSink {
    store: PostgresStore,
    key: Vec<u8>,
}

#[async_trait::async_trait]
impl AuditSink for PostgresAuditSink {
    async fn record(&self, event: AuditEvent) -> Result<(), KoloError> {
        self.store.append_audit(&event, &self.key).await
    }
}
