use serde_json::{json, Value};

/// Reusable schemas and the bearer security scheme.
pub(crate) fn components() -> Value {
    json!({
        "schemas": {
            "Money": {
                "type": "string",
                "description": "Exact decimal money string with 8 fractional digits.",
                "pattern": "^-?[0-9]+\\.[0-9]{8}$",
                "examples": ["10.00000000"],
            },
            "Cursor": {
                "type": "string",
                "description": "Opaque pagination cursor. Pass it back unchanged; do not parse it.",
            },
            "Timestamp": {
                "type": "string",
                "format": "date-time",
                "description": "UTC instant, ISO 8601 with fractional seconds.",
            },
            "Error": {
                "type": "object",
                "description": "The single transport error envelope.",
                "required": ["code", "message"],
                "properties": {
                    "code": {
                        "type": "string",
                        "description": "Stable machine-readable error code.",
                    },
                    "message": {
                        "type": "string",
                        "description": "Client-facing message; internal failures are redacted.",
                    }
                },
                "additionalProperties": false,
            },
            "Health": health_schema(),
        },
        "securitySchemes": {
            "bearerAuth": {
                "type": "http",
                "scheme": "bearer",
                "bearerFormat": "JWT",
                "description": "HS256 compact token carrying sub, org and permissions.",
            }
        }
    })
}

fn health_schema() -> Value {
    json!({
        "type": "object",
        "description": "Ledger readiness reported by GET /health.",
        "required": ["status", "features", "policy", "operations"],
        "properties": {
            "status": {
                "type": "string",
                "enum": ["ok", "degraded"],
            },
            "features": {
                "type": "object",
                "required": ["profile", "disabled", "degraded", "multi_tenant", "allow_delegated_authz"],
                "properties": {
                    "profile": {
                        "type": "object",
                        "additionalProperties": {"type": "boolean"},
                    },
                    "disabled": {
                        "type": "array",
                        "items": {"type": "string"},
                    },
                    "degraded": {"type": "boolean"},
                    "multi_tenant": {"type": "boolean"},
                    "allow_delegated_authz": {"type": "boolean"},
                },
                "additionalProperties": false,
            },
            "policy": {
                "type": "object",
                "required": ["allow_system_account_posting", "include_error_details", "require_distinct_approver", "approver_permission"],
                "properties": {
                    "allow_system_account_posting": {"type": "boolean"},
                    "include_error_details": {"type": "boolean"},
                    "require_distinct_approver": {"type": "boolean"},
                    "approver_permission": {"type": "string"},
                },
                "additionalProperties": false,
            },
            "operations": {
                "type": "array",
                "description": "Registered operation names, sorted.",
                "items": {"type": "string"},
            },
        },
        "additionalProperties": false,
    })
}
