use serde_json::{json, Value};

use super::{error_responses, operation_kind};

/// One `POST /ops/<operation>` path item.
pub(crate) fn operation_path(operation: &str) -> Value {
    let mut responses = error_responses::error_responses();
    responses.insert("200".to_owned(), success_response());
    json!({
        "post": {
            "operationId": operation,
            "summary": summary(operation),
            "description": summary(operation),
            "tags": [operation_kind::tag(operation)],
            "security": [{"bearerAuth": []}],
            "requestBody": request_body(),
            "responses": Value::Object(responses),
            "x-kolo-operation": operation,
            "x-kolo-kind": operation_kind::kind(operation),
        }
    })
}

fn summary(operation: &str) -> String {
    format!("Invoke the {operation} operation")
}

fn request_body() -> Value {
    json!({
        "required": true,
        "content": {
            "application/json": {
                "schema": {
                    "type": "object",
                    "description": "Operation-specific request body.",
                    "additionalProperties": true,
                }
            }
        }
    })
}

fn success_response() -> Value {
    json!({
        "description": "Operation result.",
        "content": {
            "application/json": {
                "schema": {
                    "type": "object",
                    "description": "Operation-specific result body.",
                    "additionalProperties": true,
                }
            }
        }
    })
}
