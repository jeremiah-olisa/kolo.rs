//! The JavaScript ledger handle and its async dispatch surface.

use std::sync::{Arc, Mutex};

use kolo_core::ports::{
    HashKeyProvider, PrincipalAuthz, StaticHashKeyProvider, WILDCARD_PERMISSION,
};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Principal};
use kolo_server::build_context;
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::{PostgresConfig, PostgresStore};
use napi::bindgen_prelude::Status;
use napi_derive::napi;
use serde_json::{json, Value};

use crate::audit_sink::PostgresAuditSink;
use crate::config::KoloConfig;

/// A live in-process Kolo ledger.
///
/// `open`, `call` and `health` are native `async` functions: napi-rs runs the
/// Rust future on its Tokio runtime and resolves the JavaScript promise, so
/// the event loop is never blocked. `close` drops the handle and releases the
/// Postgres pool once in-flight calls finish.
#[napi]
pub struct KoloLedger {
    ledger: Mutex<Option<Arc<Ledger>>>,
    config: Arc<LedgerConfig>,
}

#[napi]
impl KoloLedger {
    /// Connect to PostgreSQL and build the same ledger the HTTP server uses.
    #[napi(factory)]
    pub async fn open(config: KoloConfig) -> napi::Result<Self> {
        build(config).await.map_err(to_napi_error)
    }

    /// Dispatch one registered operation and return its JSON result.
    ///
    /// A domain failure rejects with a JavaScript `Error` whose `code` is the
    /// stable ledger code (`validation_failed`, `not_found`, …).
    #[napi]
    pub async fn call(&self, operation: String, request: Value) -> napi::Result<Value> {
        let ledger = self.handle()?;
        ledger
            .call(&operation, request)
            .await
            .map_err(to_napi_error)
    }

    /// Status, feature profile, policy and registered operation names.
    #[napi]
    pub async fn health(&self) -> napi::Result<Value> {
        let ledger = self.handle()?;
        Ok(health_body(&self.config, ledger.operations()))
    }

    /// Registered operation names, sorted.
    #[napi]
    pub fn operations(&self) -> Vec<String> {
        self.ledger
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|ledger| ledger.operations()))
            .unwrap_or_default()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// Drop the ledger handle and release its Postgres pool.
    ///
    /// Idempotent. A call already in flight holds its own reference and still
    /// completes; calls started after `close` reject with code `closed`.
    #[napi]
    pub fn close(&self) {
        if let Ok(mut guard) = self.ledger.lock() {
            guard.take();
        }
    }

    fn handle(&self) -> napi::Result<Arc<Ledger>> {
        self.ledger
            .lock()
            .map_err(|_| closed_error())?
            .clone()
            .ok_or_else(closed_error)
    }
}

async fn build(config: KoloConfig) -> Result<KoloLedger, KoloError> {
    let schema = config.resolved_schema();
    let ledger_config = Arc::new(ledger_config(&schema, &config));
    ledger_config.validate()?;

    let store = connect_store(&config, &schema).await?;
    let hash_keys = hash_key_authority(&config)?;
    let (_, audit_key) = hash_keys.resolve(None)?;
    let principal = principal(&config)?;
    let audit = Arc::new(PostgresAuditSink::new(store.clone(), audit_key));
    let ledger = assemble(ledger_config.clone(), principal, audit, store, hash_keys)?;

    Ok(KoloLedger {
        ledger: Mutex::new(Some(Arc::new(ledger))),
        config: ledger_config,
    })
}

fn ledger_config(schema: &str, config: &KoloConfig) -> LedgerConfig {
    LedgerConfig {
        schema: schema.to_owned(),
        book_scoped_balance_checks: config.book_scoped_balance_checks.unwrap_or(true),
        ..LedgerConfig::default()
    }
}

async fn connect_store(config: &KoloConfig, schema: &str) -> Result<PostgresStore, KoloError> {
    let store_config = PostgresConfig {
        rls_enabled: config.rls_enabled.unwrap_or(false),
        ..PostgresConfig::default()
    };
    PostgresStore::connect_with_config(&config.database_url, schema, store_config).await
}

fn hash_key_authority(config: &KoloConfig) -> Result<Arc<dyn HashKeyProvider>, KoloError> {
    let key = config.hmac_key()?;
    Ok(Arc::new(StaticHashKeyProvider::new(
        config.resolved_key_id(),
        key,
    )))
}

fn principal(config: &KoloConfig) -> Result<Principal, KoloError> {
    let organisation = LedgerId::parse_dotnet_str(config.organisation_id.trim())
        .map_err(|_| KoloError::Config("organisationId is not a canonical GUID".to_owned()))?;
    Ok(Principal::new(LedgerId::ZERO, Some(organisation)).with_permissions([WILDCARD_PERMISSION]))
}

fn assemble(
    config: Arc<LedgerConfig>,
    principal: Principal,
    audit: Arc<PostgresAuditSink>,
    store: PostgresStore,
    hash_keys: Arc<dyn HashKeyProvider>,
) -> Result<Ledger, KoloError> {
    let context = build_context(
        (*config).clone(),
        principal,
        Arc::new(PrincipalAuthz),
        audit,
        Arc::new(store.clone()),
        hash_keys,
    )
    .with_reads(Arc::new(store.clone()))
    .with_journal_store(Arc::new(store.clone()))
    .with_audit_store(Arc::new(store.clone()))
    .with_period_store(Arc::new(store));
    default_ledger(context)
}

fn health_body(config: &LedgerConfig, operations: Vec<&'static str>) -> Value {
    json!({
        "status": health_status(config.features.is_degraded()),
        "features": config.feature_status(),
        "policy": {
            "allow_system_account_posting": config.allow_system_account_posting,
            "include_error_details": config.include_error_details,
            "require_distinct_approver": config.require_distinct_approver,
            "approver_permission": config.approver_permission,
            "audit_failure_is_fatal": config.audit_failure_is_fatal,
        },
        "operations": operations,
    })
}

fn health_status(degraded: bool) -> &'static str {
    if degraded {
        "degraded"
    } else {
        "ok"
    }
}

/// Map a domain error to a JavaScript error carrying a stable code.
///
/// napi-rs has no custom `code` field on its `Error` type, so the code is
/// encoded as a `kolo:<code>:` prefix. The package wrapper strips the prefix
/// and sets `error.code`, keeping the message unchanged for consumers.
fn to_napi_error(error: KoloError) -> napi::Error {
    napi::Error::new(
        Status::GenericFailure,
        format!("kolo:{}:{}", error.code(), error.public_message()),
    )
}

fn closed_error() -> napi::Error {
    napi::Error::new(
        Status::GenericFailure,
        "kolo:closed:ledger is closed".to_owned(),
    )
}
