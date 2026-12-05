use axum::extract::State;
use axum::Json;
use kolo_core::LedgerConfig;
use serde_json::{json, Value};

use crate::app_state::AppState;
use crate::constants::{HEALTH_STATUS_DEGRADED, HEALTH_STATUS_OK};

/// Readiness handler. Reads only the ledger's config and registry.
pub(crate) async fn health(State(state): State<AppState>) -> Json<Value> {
    let config = state.ledger.context().config.as_ref();
    Json(health_body(config, state.ledger.operations()))
}

pub(crate) fn health_body(config: &LedgerConfig, operations: Vec<&'static str>) -> Value {
    json!({
        "status": health_status(config.features.is_degraded()),
        "features": config.feature_status(),
        "policy": health_policy(config),
        "operations": operations,
    })
}

fn health_status(degraded: bool) -> &'static str {
    if degraded {
        HEALTH_STATUS_DEGRADED
    } else {
        HEALTH_STATUS_OK
    }
}

fn health_policy(config: &LedgerConfig) -> Value {
    json!({
        "allow_system_account_posting": config.allow_system_account_posting,
        "include_error_details": config.include_error_details,
        "require_distinct_approver": config.require_distinct_approver,
        "approver_permission": config.approver_permission,
        "audit_failure_is_fatal": config.audit_failure_is_fatal,
    })
}
