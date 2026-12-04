//! Operation kind and tag derived from the operation name.
//!
//! The action segment (after the module dot) starts with a verb. Write verbs
//! are listed explicitly so an unfamiliar read verb fails safe to `read`
//! rather than claiming to mutate the ledger.

/// Leading action verbs that mutate ledger state.
const WRITE_PREFIXES: &[&str] = &[
    "create",
    "update_",
    "record_",
    "reverse_",
    "validate_",
    "ensure",
    "lock",
    "unlock",
    "close_",
    "verify_",
    "export_",
];

/// `"read"` or `"write"` for the operation's action verb.
pub(crate) fn kind(operation: &str) -> &'static str {
    if WRITE_PREFIXES
        .iter()
        .any(|prefix| action(operation).starts_with(prefix))
    {
        "write"
    } else {
        "read"
    }
}

/// OpenAPI tag: the module prefix before the dot.
pub(crate) fn tag(operation: &str) -> &str {
    operation
        .split_once('.')
        .map_or("ledger", |(module, _)| module)
}

fn action(operation: &str) -> &str {
    operation
        .split_once('.')
        .map_or(operation, |(_, action)| action)
}
