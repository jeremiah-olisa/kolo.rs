//! Pure request shaping for `periods.ensure_future`.

use super::constants::{DEFAULT_MONTHS_AHEAD, MAX_MONTHS_AHEAD};

/// Months to create: the caller's request, defaulted and capped.
pub fn months_ahead(requested: Option<u32>) -> u32 {
    requested
        .unwrap_or(DEFAULT_MONTHS_AHEAD)
        .min(MAX_MONTHS_AHEAD)
}
