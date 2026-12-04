use serde_json::{json, Value};

/// Top-level tag declarations. Operating tags mirror the module prefix of
/// each operation name; `health` covers the unauthenticated readiness route.
pub(crate) fn tags() -> Value {
    json!([
        {"name": "health", "description": "Unauthenticated ledger readiness."},
        {"name": "accounts", "description": "Chart of accounts and balances."},
        {"name": "journal", "description": "Journal entries and posting."},
        {"name": "reporting", "description": "Read models and exports."},
        {"name": "periods", "description": "Accounting period existence and locks."},
        {"name": "books", "description": "Book sets and reconciliation."},
        {"name": "audit", "description": "Audit chain and integrity verification."},
        {"name": "closing", "description": "Period close and generated entries."},
    ])
}
