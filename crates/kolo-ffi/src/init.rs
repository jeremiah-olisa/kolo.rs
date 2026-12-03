use std::ffi::c_char;
use std::sync::Arc;

use base64::Engine as _;
use kolo_core::ports::{KoloStore, NoopAuditSink, StaticAuthz, StaticHashKeyProvider, SystemClock};
use kolo_core::{ActionContext, KoloError, LedgerConfig, LedgerId, Principal};
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;

use crate::constants::{INIT_FAILURE, INIT_SUCCESS, MIN_HMAC_KEY_LEN};
use crate::state::{State, STATE};
use crate::strings::read_string;

/// Build the global ledger, converting any failure into the C return code.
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
    let result = std::panic::catch_unwind(|| unsafe {
        init_state(
            database_url,
            schema,
            organisation_id,
            hmac_key_base64,
            key_id,
        )
    });
    match result {
        Ok(Ok(())) => INIT_SUCCESS,
        _ => INIT_FAILURE,
    }
}

unsafe fn init_state(
    database_url: *const c_char,
    schema: *const c_char,
    organisation_id: *const c_char,
    hmac_key_base64: *const c_char,
    key_id: *const c_char,
) -> Result<(), KoloError> {
    let database_url = unsafe { read_string(database_url)? };
    let schema = unsafe { read_string(schema)? };
    let organisation_id = unsafe { read_string(organisation_id)? };
    let key_id = unsafe { read_string(key_id)? };
    let key = decode_key(hmac_key_base64)?;
    let organisation_id = parse_organisation(&organisation_id)?;
    let runtime = build_runtime()?;
    let store = connect_store(&runtime, &database_url, &schema)?;
    let context = build_context(schema, organisation_id, store, key_id, key);
    let ledger = build_ledger(context)?;
    STATE
        .set(State { runtime, ledger })
        .map_err(|_| KoloError::Config("kolo_init called twice".to_owned()))
}

unsafe fn decode_key(hmac_key_base64: *const c_char) -> Result<Vec<u8>, KoloError> {
    let encoded = unsafe { read_string(hmac_key_base64)? };
    let key = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|error| KoloError::Config(format!("invalid HMAC key: {error}")))?;
    if key.len() < MIN_HMAC_KEY_LEN {
        return Err(KoloError::Config(format!(
            "HMAC key must be >= {MIN_HMAC_KEY_LEN} bytes"
        )));
    }
    Ok(key)
}

fn parse_organisation(value: &str) -> Result<LedgerId, KoloError> {
    LedgerId::parse_dotnet_str(value)
        .map_err(|_| KoloError::Validation("organisation id is not a GUID".to_owned()))
}

fn build_runtime() -> Result<tokio::runtime::Runtime, KoloError> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| KoloError::Config(format!("runtime: {error}")))
}

fn connect_store(
    runtime: &tokio::runtime::Runtime,
    database_url: &str,
    schema: &str,
) -> Result<Arc<PostgresStore>, KoloError> {
    let store = runtime.block_on(PostgresStore::connect(database_url, schema))?;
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
        principal: Principal::new(LedgerId::ZERO, Some(organisation_id)),
        clock: Arc::new(SystemClock),
        ids: Arc::new(kolo_core::ports::MonotonicIdSource::default()),
        authz: Arc::new(StaticAuthz::allow_all()),
        audit: Arc::new(NoopAuditSink),
        store: store.clone() as Arc<dyn KoloStore>,
        reads: Some(store.clone()),
        journals: Some(store.clone()),
        audits: Some(store.clone()),
        periods: Some(store),
        hash_keys: Arc::new(StaticHashKeyProvider::new(Some(key_id), key)),
    }
}

fn build_ledger(context: ActionContext) -> Result<Arc<Ledger>, KoloError> {
    Ok(Arc::new(default_ledger(context)?))
}
