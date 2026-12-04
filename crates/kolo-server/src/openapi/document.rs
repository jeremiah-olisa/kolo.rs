use serde_json::{json, Value};

use super::{components, info, paths, servers, tags};

/// Build the OpenAPI 3.1 document for the supplied operation names.
///
/// `operations` is the registry's sorted operation list; callers pass
/// `Ledger::operations()` so the contract can never list an unregistered
/// action.
pub fn document(operations: &[&str]) -> Value {
    json!({
        "openapi": "3.1.0",
        "info": info::info(),
        "servers": servers::servers(),
        "tags": tags::tags(),
        "paths": paths::paths(operations),
        "components": components::components(),
        "x-kolo-wire-types": {
            "money": {"$ref": "#/components/schemas/Money"},
            "cursor": {"$ref": "#/components/schemas/Cursor"},
            "timestamp": {"$ref": "#/components/schemas/Timestamp"},
        },
    })
}
