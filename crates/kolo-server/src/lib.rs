//! axum transport for Kolo.Ledger.
//!
//! This crate is a thin door. Every operation request is handed to
//! [`kolo_service::Ledger::call`]; routes never reach the store, SQL, clock or
//! hash logic. Tenant scope is carried by the [`ActionContext`] principal and
//! is never read from an HTTP body.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use kolo_core::ports::{
    AuditSink, Authz, HashKeyProvider, KoloStore, MonotonicIdSource, SystemClock,
};
use kolo_core::{ActionContext, KoloError, LedgerConfig, Principal};
use kolo_service::Ledger;
use serde_json::{json, Value};

#[derive(Clone)]
struct AppState {
    ledger: Arc<Ledger>,
}

/// Build the axum router.
///
/// Both routes are intentionally thin: `/health` reads only the ledger's
/// context/registry, and `/ops/{operation}` delegates to the dispatcher.
pub fn router(ledger: Arc<Ledger>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ops/{operation}", post(run_operation))
        .with_state(AppState { ledger })
}

/// Assemble the dispatcher context used by the server.
///
/// Clock and identifier source use the scaffold ports. Authorization, audit
/// and storage are injected so the transport can be wired with test doubles or
/// a Postgres store without putting provider code in the routes.
pub fn build_context(
    config: LedgerConfig,
    principal: Principal,
    authz: Arc<dyn Authz>,
    audit: Arc<dyn AuditSink>,
    store: Arc<dyn KoloStore>,
    hash_keys: Arc<dyn HashKeyProvider>,
) -> ActionContext {
    ActionContext {
        config: Arc::new(config),
        principal,
        clock: Arc::new(SystemClock),
        ids: Arc::new(MonotonicIdSource::default()),
        authz,
        audit,
        store,
        reads: None,
        journals: None,
        audits: None,
        periods: None,
        hash_keys,
    }
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    let config = state.ledger.context().config.as_ref();
    Json(health_body(config, state.ledger.operations()))
}

fn health_body(config: &LedgerConfig, operations: Vec<&'static str>) -> Value {
    let degraded = config.features.is_degraded();
    json!({
        "status": if degraded { "degraded" } else { "ok" },
        "features": config.feature_status(),
        "operations": operations,
    })
}

async fn run_operation(
    State(state): State<AppState>,
    Path(operation): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    state
        .ledger
        .call(&operation, body)
        .await
        .map(Json)
        .map_err(ApiError::from_kolo)
}

struct ApiError {
    status: StatusCode,
    body: Value,
}

impl ApiError {
    fn from_kolo(error: KoloError) -> Self {
        Self {
            status: error_status(&error),
            body: error_body(&error),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

/// Stable transport status per domain error. The set is deliberately explicit
/// so a new `KoloError` variant cannot silently become a 200 or a leaked 500.
fn error_status(error: &KoloError) -> StatusCode {
    match error {
        KoloError::Validation(_) => StatusCode::BAD_REQUEST,
        KoloError::PermissionDenied(_) => StatusCode::FORBIDDEN,
        KoloError::Config(_) => StatusCode::INTERNAL_SERVER_ERROR,
        KoloError::NotFound(_) => StatusCode::NOT_FOUND,
        KoloError::Conflict(_) => StatusCode::CONFLICT,
        KoloError::PeriodLocked(_) => StatusCode::UNPROCESSABLE_ENTITY,
        KoloError::Integrity(_) => StatusCode::INTERNAL_SERVER_ERROR,
        KoloError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
        KoloError::Serialization(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn error_body(error: &KoloError) -> Value {
    json!({
        "code": error.code(),
        "message": public_error_message(error),
    })
}

/// Client-facing message. Internal failures keep their stable code but do not
/// echo database text, configuration details or hash material to callers.
fn public_error_message(error: &KoloError) -> String {
    match error {
        KoloError::Validation(message)
        | KoloError::PermissionDenied(message)
        | KoloError::NotFound(message)
        | KoloError::Conflict(message)
        | KoloError::PeriodLocked(message) => message.clone(),
        KoloError::Config(_) => "configuration invalid".to_owned(),
        KoloError::Integrity(_) => "ledger integrity check failed".to_owned(),
        KoloError::Store(_) => "storage operation failed".to_owned(),
        KoloError::Serialization(_) => "request or response serialization failed".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kolo_core::LedgerFeatures;

    #[test]
    fn error_status_maps_every_variant_to_a_stable_status() {
        let serialization = serde_json::from_str::<Value>("{").expect_err("invalid JSON");
        let cases = [
            (
                KoloError::Validation("bad request".into()),
                StatusCode::BAD_REQUEST,
            ),
            (
                KoloError::PermissionDenied("finance.account.manage".into()),
                StatusCode::FORBIDDEN,
            ),
            (
                KoloError::Config("bad config".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
            (
                KoloError::NotFound("no.such.operation".into()),
                StatusCode::NOT_FOUND,
            ),
            (
                KoloError::Conflict("already exists".into()),
                StatusCode::CONFLICT,
            ),
            (
                KoloError::PeriodLocked("2026-01".into()),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                KoloError::Integrity("chain mismatch".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
            (
                KoloError::Store("connection refused".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
            (
                KoloError::Serialization(serialization),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(
                error_status(&error),
                expected,
                "unexpected status for {error}"
            );
        }
    }

    #[test]
    fn error_body_has_code_and_message_without_internal_text() {
        let error = KoloError::Store("connection refused: password=secret".into());
        let body = error_body(&error);

        assert_eq!(body["code"].as_str(), Some("store_error"));
        assert_eq!(body["message"].as_str(), Some("storage operation failed"));
        assert!(!body.to_string().contains("password=secret"));
    }

    #[test]
    fn health_is_ok_and_lists_operations() {
        let operations = vec!["accounts.create_account", "journal.record_entry"];
        let body = health_body(&LedgerConfig::default(), operations);

        assert_eq!(body["status"].as_str(), Some("ok"));
        assert_eq!(body["features"]["degraded"].as_bool(), Some(false));
        assert_eq!(body["features"]["multi_tenant"].as_bool(), Some(false));
        assert_eq!(
            body["operations"],
            json!(["accounts.create_account", "journal.record_entry"])
        );
    }

    #[test]
    fn health_reports_degraded_when_a_feature_is_disabled() {
        let config = LedgerConfig {
            features: LedgerFeatures {
                access_log: false,
                ..LedgerFeatures::default()
            },
            ..LedgerConfig::default()
        };
        let body = health_body(&config, Vec::new());

        assert_eq!(body["status"].as_str(), Some("degraded"));
        assert_eq!(body["features"]["degraded"].as_bool(), Some(true));
        let disabled = body["features"]["disabled"]
            .as_array()
            .expect("disabled flags must be an array");
        assert!(disabled
            .iter()
            .any(|flag| flag.as_str() == Some("access_log")));
        assert_eq!(body["operations"], json!([]));
    }
}
