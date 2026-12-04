use serde_json::{json, Value};

use crate::openapi::references;

/// The unauthenticated readiness route.
pub(crate) fn health_path() -> Value {
    json!({
        "get": {
            "operationId": "health",
            "summary": "Read ledger readiness",
            "description": "Reports feature state, policy flags and the registered operations.",
            "tags": ["health"],
            "security": [],
            "responses": {
                "200": {
                    "description": "Readiness payload.",
                    "content": {
                        "application/json": {
                            "schema": {"$ref": references::HEALTH_SCHEMA}
                        }
                    }
                }
            }
        }
    })
}
