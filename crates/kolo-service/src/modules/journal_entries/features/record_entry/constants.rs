//! Field limits for a `journal.record_entry` request.

/// A reference is stored as `varchar(255)`.
pub(super) const MAX_REFERENCE_LEN: usize = 255;

/// Free-text descriptions are capped to keep the wire payload bounded.
pub(super) const MAX_DESCRIPTION_LEN: usize = 1000;
