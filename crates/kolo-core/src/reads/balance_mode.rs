use serde::{Deserialize, Serialize};

/// Which source answers a balance read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BalanceMode {
    /// Existing C# semantics: aggregate every line inside the transaction.
    Authoritative,
    /// Snapshot + delta. Falls back to authoritative when no snapshot or when
    /// the query is not snapshot-safe (no book, or an as-of date is requested).
    #[default]
    Snapshot,
}
