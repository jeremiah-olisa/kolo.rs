use serde_json::{json, Map, Value};

use super::references;

/// Every status the transport can return, in the order a caller may meet them.
const ERROR_STATUSES: &[&str] = &["400", "401", "403", "404", "409", "422", "500", "503"];

/// Shared error responses, each referencing the single `Error` component.
pub(crate) fn error_responses() -> Map<String, Value> {
    let mut responses = Map::new();
    for status in ERROR_STATUSES {
        responses.insert((*status).to_owned(), response(status));
    }
    responses
}

fn response(status: &str) -> Value {
    json!({
        "description": description(status),
        "content": {
            "application/json": {
                "schema": {"$ref": references::ERROR_SCHEMA}
            }
        }
    })
}

fn description(status: &str) -> &'static str {
    match status {
        "400" => "validation_failed or serialization_error.",
        "401" => "unauthorized: a valid bearer token is required.",
        "403" => "permission_denied.",
        "404" => "not_found: no operation or resource with that name.",
        "409" => "conflict.",
        "422" => "period_locked.",
        "500" => "configuration_invalid, integrity_violation or store_error.",
        "503" => "timeout.",
        _ => "Request failed.",
    }
}
