//! Bounds for `periods.ensure_future`.

/// How many months ahead are created when the caller asks for none.
pub(super) const DEFAULT_MONTHS_AHEAD: u32 = 12;

/// Hard cap on a single ensure-future request.
pub(super) const MAX_MONTHS_AHEAD: u32 = 60;
