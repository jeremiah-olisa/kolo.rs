//! Operation dispatch for `kolo_call` and `kolo_call_as`.

use std::ffi::c_char;

use kolo_core::KoloError;
use serde_json::Value;

use crate::errors;
use crate::runtime_probe;
use crate::state::{State, STATE};
use crate::strings::read_string;
use crate::test_hooks;

/// Forward one `call(op, json)` as the ledger's wildcard init principal.
///
/// # Safety
/// `operation` and `request_json` must be null or valid NUL-terminated UTF-8
/// strings.
pub(crate) unsafe fn call(operation: *const c_char, request_json: *const c_char) -> *mut c_char {
    if runtime_probe::has_current_runtime() {
        return errors::runtime_conflict();
    }
    let pair = unsafe { read_pair(operation, request_json) };
    let (operation, request_json) = match pair {
        Ok(pair) => pair,
        Err(error) => return errors::kolo(&error),
    };
    if let Some(body) = test_hooks::dispatch(&operation, &request_json) {
        return body;
    }
    let Some(state) = STATE.get() else {
        return errors::not_initialised();
    };
    dispatch(state, &operation, &request_json)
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
    if runtime_probe::has_current_runtime() {
        return errors::runtime_conflict();
    }
    let Some((token, secret)) = (unsafe { read_auth(token, auth_secret) }) else {
        return errors::unauthorized("invalid C string");
    };
    let Ok((operation, request_json)) = (unsafe { read_pair(operation, request_json) }) else {
        return errors::unauthorized("invalid C string");
    };
    let Some(state) = STATE.get() else {
        return errors::not_initialised();
    };
    let auth = kolo_server::AuthConfig::hs256(secret.as_bytes());
    let Some(principal) = auth.principal_from_token(&token) else {
        return errors::unauthorized("invalid bearer token");
    };
    dispatch_as(state, principal, &operation, &request_json)
}

unsafe fn read_pair(
    operation: *const c_char,
    request_json: *const c_char,
) -> Result<(String, String), KoloError> {
    Ok((unsafe { read_string(operation) }?, unsafe {
        read_string(request_json)
    }?))
}

unsafe fn read_auth(token: *const c_char, auth_secret: *const c_char) -> Option<(String, String)> {
    Some((
        unsafe { read_string(token) }.ok()?,
        unsafe { read_string(auth_secret) }.ok()?,
    ))
}

fn dispatch(state: &State, operation: &str, request_json: &str) -> *mut c_char {
    let request = match parse_request(request_json) {
        Ok(request) => request,
        Err(error) => return errors::kolo(&error),
    };
    match state
        .runtime
        .block_on(state.ledger.call(operation, request))
    {
        Ok(value) => errors::value(&value),
        Err(error) => errors::kolo(&error),
    }
}

fn dispatch_as(
    state: &State,
    principal: kolo_core::Principal,
    operation: &str,
    request_json: &str,
) -> *mut c_char {
    let request = match parse_request(request_json) {
        Ok(request) => request,
        Err(error) => return errors::kolo(&error),
    };
    let ledger = state.ledger.with_principal(principal);
    match state.runtime.block_on(ledger.call(operation, request)) {
        Ok(value) => errors::value(&value),
        Err(error) => errors::kolo(&error),
    }
}

fn parse_request(request_json: &str) -> Result<Value, KoloError> {
    serde_json::from_str(request_json).map_err(KoloError::Serialization)
}
