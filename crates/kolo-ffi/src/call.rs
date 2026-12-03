use std::ffi::c_char;

use kolo_core::KoloError;
use serde_json::Value;

use crate::state::{State, STATE};
use crate::strings::{leak, read_string};

/// Forward one `call(op, json)` as the ledger's fixed principal.
///
/// # Safety
/// `operation` and `request_json` must be null or valid NUL-terminated UTF-8
/// strings.
pub(crate) unsafe fn call(operation: *const c_char, request_json: *const c_char) -> *mut c_char {
    let (operation, request_json) = match (unsafe { read_string(operation) }, unsafe {
        read_string(request_json)
    }) {
        (Ok(operation), Ok(request_json)) => (operation, request_json),
        _ => return leak("{\"code\":\"validation_failed\",\"message\":\"invalid C string\"}"),
    };
    let Some(state) = STATE.get() else {
        return leak("{\"code\":\"configuration_invalid\",\"message\":\"not initialised\"}");
    };
    invoke(state, &operation, &request_json)
}

fn invoke(state: &State, operation: &str, request_json: &str) -> *mut c_char {
    let request: Value = match serde_json::from_str(request_json) {
        Ok(request) => request,
        Err(error) => return leak(&validation_failure(&error)),
    };
    let value = match state
        .runtime
        .block_on(state.ledger.call(operation, request))
    {
        Ok(value) => value,
        Err(error) => error_value(&error),
    };
    leak(&value.to_string())
}

/// Forward one `call(op, json)` as the principal in a verified HS256 token.
///
/// # Safety
/// All pointers must be null or valid NUL-terminated UTF-8 strings.
pub(crate) unsafe fn call_as(
    token: *const c_char,
    auth_secret: *const c_char,
    operation: *const c_char,
    request_json: *const c_char,
) -> *mut c_char {
    let (token, secret, operation, request_json) = match (
        unsafe { read_string(token) },
        unsafe { read_string(auth_secret) },
        unsafe { read_string(operation) },
        unsafe { read_string(request_json) },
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
    invoke_as(state, principal, &operation, &request_json)
}

fn invoke_as(
    state: &State,
    principal: kolo_core::Principal,
    operation: &str,
    request_json: &str,
) -> *mut c_char {
    let request: Value = match serde_json::from_str(request_json) {
        Ok(request) => request,
        Err(error) => return leak(&validation_failure(&error)),
    };
    let value = match state.runtime.block_on(
        state
            .ledger
            .with_principal(principal)
            .call(operation, request),
    ) {
        Ok(value) => value,
        Err(error) => error_value(&error),
    };
    leak(&value.to_string())
}

fn validation_failure(error: &serde_json::Error) -> String {
    format!(
        "{{\"code\":\"validation_failed\",\"message\":{}}}",
        serde_json::to_string(&error.to_string()).unwrap_or_default()
    )
}

fn error_value(error: &KoloError) -> Value {
    serde_json::json!({
        "code": error.code(),
        "message": error.to_string(),
    })
}
