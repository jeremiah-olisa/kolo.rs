use serde_json::{json, Value};

/// Document metadata. The version tracks the crate version.
pub(crate) fn info() -> Value {
    json!({
        "title": "Kolo Ledger API",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "The HTTP door for the Kolo ledger operation registry. \
                        Every operation is a POST to /ops/{operation} and is \
                        dispatched by name.",
        "contact": {"name": "Kolo Ledger"},
    })
}
