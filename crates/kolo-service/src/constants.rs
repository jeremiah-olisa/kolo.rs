//! Shared literal configuration for the service crate.
//!
//! Feature-specific values (CSV caps, closing account codes, v2 operation
//! names) live in a `constants` module next to the code that owns them.

/// Currency assumed when a request does not supply one.
pub(crate) const DEFAULT_CURRENCY: &str = "NGN";

/// Pagination keys the v2 read facade refuses: only keyset cursors exist.
pub(crate) const OFFSET_PAGINATION_KEYS: [&str; 6] =
    ["offset", "page", "pageSize", "page_size", "skip", "take"];

/// `LedgerStatus::status` when the registry is complete.
pub(crate) const STATUS_OK: &str = "ok";

/// `LedgerStatus::status` when a feature is disabled or an operation is missing.
pub(crate) const STATUS_DEGRADED: &str = "degraded";
