use serde_json::{json, Value};

/// Server list. The local bind is the scaffold default; deployments override it.
pub(crate) fn servers() -> Value {
    json!([
        {
            "url": "http://localhost:8080",
            "description": "Local scaffold server",
        }
    ])
}
