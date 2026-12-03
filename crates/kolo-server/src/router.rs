use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use kolo_core::ports::{
    AuditSink, Authz, HashKeyProvider, KoloStore, MonotonicIdSource, SystemClock,
};
use kolo_core::{ActionContext, LedgerConfig, Principal};
use kolo_service::Ledger;
use serde_json::Value;

use crate::api_error::ApiError;
use crate::app_state::AppState;
use crate::auth_config::AuthConfig;
use crate::constants::{HEALTH_ROUTE, OPERATION_PARAM, OPS_PREFIX};
use crate::health::health;

/// Build the axum router.
///
/// Both routes are intentionally thin: `/health` reads only the ledger's
/// context/registry, and `/ops/{operation}` delegates to the dispatcher.
pub fn router(ledger: Arc<Ledger>) -> Router {
    router_with_auth(ledger, None)
}

/// Router with trusted per-request tenant resolution. When `auth` is set,
/// every operation requires a valid HS256 bearer token.
pub fn router_with_auth(ledger: Arc<Ledger>, auth: Option<Arc<AuthConfig>>) -> Router {
    Router::new()
        .route(HEALTH_ROUTE, get(health))
        .route(&operation_route(), post(run_operation))
        .with_state(AppState { ledger, auth })
}

fn operation_route() -> String {
    format!("{OPS_PREFIX}{OPERATION_PARAM}")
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

async fn run_operation(
    State(state): State<AppState>,
    Path(operation): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let result = match &state.auth {
        Some(auth) => {
            let principal = auth.principal(&headers)?;
            state
                .ledger
                .with_principal(principal)
                .call(&operation, body)
                .await
        }
        None => state.ledger.call(&operation, body).await,
    };
    result.map(Json).map_err(ApiError::from_kolo)
}
