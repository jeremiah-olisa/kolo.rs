use serde_json::{Map, Value};

use crate::constants::{HEALTH_ROUTE, OPS_PREFIX};
use crate::openapi::{health_path, operation_path};

/// All path items: `/health` plus one `/ops/<operation>` per registered action.
pub(crate) fn paths(operations: &[&str]) -> Value {
    let mut paths = Map::new();
    paths.insert(HEALTH_ROUTE.to_owned(), health_path::health_path());
    for operation in operations {
        paths.insert(
            format!("{OPS_PREFIX}{operation}"),
            operation_path::operation_path(operation),
        );
    }
    Value::Object(paths)
}
