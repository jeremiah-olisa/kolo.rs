use super::*;
use crate::records::JournalEntryV3;

/// Verify chain links, every stored hash and the before/after balance chain
/// using one key for the whole history.
pub fn verify_integrity(entries: &[JournalEntryV3], key: &[u8]) -> AuditReport {
    verify_integrity_with(entries, |_| Ok(key.to_vec()))
}
