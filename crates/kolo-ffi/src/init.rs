//! Typed initialization and process-wide ledger installation.

use std::ffi::c_char;
use std::sync::Arc;

use base64::Engine as _;
use kolo_core::ports::{
    KoloStore, NoopAuditSink, PrincipalAuthz, StaticHashKeyProvider, SystemClock,
    WILDCARD_PERMISSION,
};
use kolo_core::{ActionContext, KoloError, LedgerConfig, LedgerId, Principal};
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;

use crate::constants::{
    INIT_ALREADY_INITIALISED, INIT_CONFIG, INIT_KEY, INIT_STORE, INIT_SUCCESS, MIN_HMAC_KEY_LEN,
};
use crate::last_error;
use crate::runtime_probe;
use crate::state::{State, STATE};
use crate::strings::read_string;

/// A typed init failure: the C return code plus the text for `kolo_last_error`.
type InitFailure = (i32, String);

/// Build the global ledger and return one of the documented init codes.
///
/// # Safety
/// All pointers must be null or valid NUL-terminated UTF-8 strings.
pub(crate) unsafe fn initialise(
    database_url: *const c_char,
    schema: *const c_char,
    organisation_id: *const c_char,
    hmac_key_base64: *const c_char,
    key_id: *const c_char,
) -> i32 {
    match unsafe {
        init_state(
            database_url,
            schema,
            organisation_id,
            hmac_key_base64,
            key_id,
        )
    } {
        Ok(()) => {
            last_error::clear();
            INIT_SUCCESS
        }
        Err((code, message)) => {
            last_error::set(message);
            code
        }
    }
}

/// Validate inputs in code order, then install the ledger at most once.
unsafe fn init_state(
    database_url: *const c_char,
    schema: *const c_char,
    organisation_id: *const c_char,
    hmac_key_base64: *const c_char,
    key_id: *const c_char,
) -> Result<(), InitFailure> {
    reject_nested_runtime()?;
    let (database_url, schema, organisation_id, key_id) =
        unsafe { read_config(database_url, schema, organisation_id, key_id) }?;
    panic_sentinel(&database_url);
    let organisation_id = parse_organisation(&organisation_id)?;
    let key = decode_key(hmac_key_base64)?;
    let runtime = build_runtime()?;
    let store = connect_store(&runtime, &database_url, &schema)?;
    let context = build_context(schema, organisation_id, store, key_id, key);
    let ledger = build_ledger(context)?;
    reject_reinit()?;
    install(runtime, ledger)
}

fn reject_nested_runtime() -> Result<(), InitFailure> {
    if runtime_probe::has_current_runtime() {
        return Err((
            INIT_CONFIG,
            "kolo_init must not be called from inside a Tokio runtime".to_owned(),
        ));
    }
    Ok(())
}

/// Test-only trigger for the panic-containment path.
#[cfg(feature = "panic-test")]
fn panic_sentinel(database_url: &str) {
    if database_url == "kolo-ffi-panic" {
        panic!("panic-test init requested");
    }
}

/// Production build: the sentinel does nothing and is compiled away.
#[cfg(not(feature = "panic-test"))]
fn panic_sentinel(_database_url: &str) {}

fn reject_reinit() -> Result<(), InitFailure> {
    if STATE.get().is_some() {
        return Err(already_initialised());
    }
    Ok(())
}

fn already_initialised() -> InitFailure {
    (
        INIT_ALREADY_INITIALISED,
        "kolo_init already succeeded in this process; isolation requires a new process".to_owned(),
    )
}

unsafe fn read_config(
    database_url: *const c_char,
    schema: *const c_char,
    organisation_id: *const c_char,
    key_id: *const c_char,
) -> Result<(String, String, String, String), InitFailure> {
    Ok((
        read_config_string(database_url)?,
        read_config_string(schema)?,
        read_config_string(organisation_id)?,
        read_config_string(key_id)?,
    ))
}

unsafe fn read_config_string(value: *const c_char) -> Result<String, InitFailure> {
    unsafe { read_string(value) }.map_err(|error| (INIT_CONFIG, error.to_string()))
}

fn parse_organisation(value: &str) -> Result<LedgerId, InitFailure> {
    LedgerId::parse_dotnet_str(value)
        .map_err(|_| (INIT_CONFIG, "organisation id is not a GUID".to_owned()))
}

unsafe fn decode_key(hmac_key_base64: *const c_char) -> Result<Vec<u8>, InitFailure> {
    let encoded =
        unsafe { read_string(hmac_key_base64) }.map_err(|error| (INIT_KEY, error.to_string()))?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|error| (INIT_KEY, format!("invalid HMAC key: {error}")))?;
    if key.len() < MIN_HMAC_KEY_LEN {
        return Err((
            INIT_KEY,
            format!("HMAC key must be >= {MIN_HMAC_KEY_LEN} bytes"),
        ));
    }
    Ok(key)
}

fn build_runtime() -> Result<tokio::runtime::Runtime, InitFailure> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| (INIT_CONFIG, format!("runtime: {error}")))
}

fn connect_store(
    runtime: &tokio::runtime::Runtime,
    database_url: &str,
    schema: &str,
) -> Result<Arc<PostgresStore>, InitFailure> {
    let store = runtime
        .block_on(PostgresStore::connect(database_url, schema))
        .map_err(|error| (INIT_STORE, error.to_string()))?;
    Ok(Arc::new(store))
}

fn build_context(
    schema: String,
    organisation_id: LedgerId,
    store: Arc<PostgresStore>,
    key_id: String,
    key: Vec<u8>,
) -> ActionContext {
    ActionContext {
        config: Arc::new(LedgerConfig {
            schema,
            ..LedgerConfig::default()
        }),
        principal: Principal::new(LedgerId::ZERO, Some(organisation_id))
            .with_permissions([WILDCARD_PERMISSION]),
        clock: Arc::new(SystemClock),
        ids: Arc::new(kolo_core::ports::MonotonicIdSource::default()),
        authz: Arc::new(PrincipalAuthz),
        audit: Arc::new(NoopAuditSink),
        store: store.clone() as Arc<dyn KoloStore>,
        reads: Some(store.clone()),
        journals: Some(store.clone()),
        audits: Some(store.clone()),
        periods: Some(store),
        hash_keys: Arc::new(StaticHashKeyProvider::new(Some(key_id), key)),
    }
}

fn build_ledger(context: ActionContext) -> Result<Arc<Ledger>, InitFailure> {
    default_ledger(context)
        .map(Arc::new)
        .map_err(|error: KoloError| (INIT_CONFIG, error.to_string()))
}

fn install(runtime: tokio::runtime::Runtime, ledger: Arc<Ledger>) -> Result<(), InitFailure> {
    STATE
        .set(State { runtime, ledger })
        .map_err(|_| already_initialised())
}
