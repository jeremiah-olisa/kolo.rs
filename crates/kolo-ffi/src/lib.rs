//! Minimal C ABI over the dispatcher.
//!
//! `kolo_init` builds the same ledger the HTTP door uses, and `kolo_call`
//! forwards one `call(op, json)` request. This is the shim a C# P/Invoke
//! adapter can sit on; it deliberately exposes no store or SQL handles.

use std::ffi::{c_char, CStr, CString};
use std::sync::{Arc, OnceLock};

use base64::Engine as _;
use kolo_core::ports::{KoloStore, NoopAuditSink, StaticAuthz, StaticHashKeyProvider, SystemClock};
use kolo_core::{ActionContext, KoloError, LedgerConfig, LedgerId, Principal};
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;

struct State {
    runtime: tokio::runtime::Runtime,
    ledger: Arc<Ledger>,
}

static STATE: OnceLock<State> = OnceLock::new();

/// Initialise the global ledger. Returns 0 on success, 1 on failure.
///
/// # Safety
/// All pointers must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn kolo_init(
    database_url: *const c_char,
    schema: *const c_char,
    organisation_id: *const c_char,
    hmac_key_base64: *const c_char,
    key_id: *const c_char,
) -> i32 {
    let result = std::panic::catch_unwind(|| {
        let database_url = read_string(database_url)?;
        let schema = read_string(schema)?;
        let organisation_id = read_string(organisation_id)?;
        let key_id = read_string(key_id)?;
        let key = base64::engine::general_purpose::STANDARD
            .decode(read_string(hmac_key_base64)?.trim())
            .map_err(|error| KoloError::Config(format!("invalid HMAC key: {error}")))?;
        if key.len() < 16 {
            return Err(KoloError::Config("HMAC key must be >= 16 bytes".to_owned()));
        }
        let organisation_id = LedgerId::parse_dotnet_str(&organisation_id)
            .map_err(|_| KoloError::Validation("organisation id is not a GUID".to_owned()))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| KoloError::Config(format!("runtime: {error}")))?;
        let store = runtime.block_on(PostgresStore::connect(&database_url, &schema))?;
        let store = Arc::new(store);
        let context = ActionContext {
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
        };
        let ledger = Arc::new(default_ledger(context)?);
        STATE
            .set(State { runtime, ledger })
            .map_err(|_| KoloError::Config("kolo_init called twice".to_owned()))
    });

    match result {
        Ok(Ok(())) => 0,
        _ => 1,
    }
}

/// Run one operation. The caller owns the returned string and must release it
/// with `kolo_free`.
///
/// # Safety
/// `operation` and `request_json` must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn kolo_call(
    operation: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    let value = match (read_string(operation), read_string(request_json)) {
        (Ok(operation), Ok(request_json)) => {
            let Some(state) = STATE.get() else {
                return leak(
                    "{\"code\":\"configuration_invalid\",\"message\":\"not initialised\"}",
                );
            };
            let request: serde_json::Value = match serde_json::from_str(&request_json) {
                Ok(value) => value,
                Err(error) => {
                    return leak(&format!(
                        "{{\"code\":\"validation_failed\",\"message\":{}}}",
                        serde_json::to_string(&error.to_string()).unwrap_or_default()
                    ))
                }
            };
            match state
                .runtime
                .block_on(state.ledger.call(&operation, request))
            {
                Ok(value) => value,
                Err(error) => serde_json::json!({
                    "code": error.code(),
                    "message": error.to_string(),
                }),
            }
        }
        _ => serde_json::json!({
            "code": "validation_failed",
            "message": "invalid C string",
        }),
    };
    leak(&value.to_string())
}

/// Run one operation as the principal in a verified HS256 bearer token.
/// The tenant is taken only from the signed claims.
///
/// # Safety
/// All pointers must be valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn kolo_call_as(
    token: *const c_char,
    auth_secret: *const c_char,
    operation: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    let (token, secret, operation, request_json) = match (
        read_string(token),
        read_string(auth_secret),
        read_string(operation),
        read_string(request_json),
    ) {
        (Ok(token), Ok(secret), Ok(operation), Ok(request_json)) => {
            (token, secret, operation, request_json)
        }
        _ => return leak("{\"code\":\"unauthorized\",\"message\":\"invalid C string\"}"),
    };
    let Some(state) = STATE.get() else {
        return leak("{\"code\":\"configuration_invalid\",\"message\":\"not initialised\"}");
    };
    let auth = kolo_server::AuthConfig::hs256(secret.as_bytes());
    let Some(principal) = auth.principal_from_token(&token) else {
        return leak("{\"code\":\"unauthorized\",\"message\":\"invalid bearer token\"}");
    };
    let request: serde_json::Value = match serde_json::from_str(&request_json) {
        Ok(value) => value,
        Err(error) => {
            return leak(&format!(
                "{{\"code\":\"validation_failed\",\"message\":{}}}",
                serde_json::to_string(&error.to_string()).unwrap_or_default()
            ))
        }
    };
    let value = match state.runtime.block_on(
        state
            .ledger
            .with_principal(principal)
            .call(&operation, request),
    ) {
        Ok(value) => value,
        Err(error) => serde_json::json!({
            "code": error.code(),
            "message": error.to_string(),
        }),
    };
    leak(&value.to_string())
}

/// Free a string returned by [`kolo_call`].
///
/// # Safety
/// `value` must be a pointer returned by `kolo_call` and not freed twice.
#[no_mangle]
pub unsafe extern "C" fn kolo_free(value: *mut c_char) {
    if !value.is_null() {
        drop(CString::from_raw(value));
    }
}

unsafe fn read_string(value: *const c_char) -> Result<String, KoloError> {
    if value.is_null() {
        return Err(KoloError::Validation("null C string".to_owned()));
    }
    CStr::from_ptr(value)
        .to_str()
        .map(str::to_owned)
        .map_err(|_| KoloError::Validation("C string is not UTF-8".to_owned()))
}

fn leak(value: &str) -> *mut c_char {
    match CString::new(value) {
        Ok(value) => value.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
