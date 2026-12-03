use super::*;
use crate::records::JournalEntryV3;
use crate::KoloError;
use async_trait::async_trait;

/// Write-side journal port. `record_entry` must be atomic: sequence
/// allocation, authoritative balance lookup, hash computation, entry insert
/// and line inserts happen in one transaction. Providers retry sequence
/// conflicts; callers never see a partial entry.
#[async_trait]
pub trait JournalStore: Send + Sync {
    async fn record_entry(
        &self,
        request: NewJournalEntry,
        key: &[u8],
    ) -> Result<JournalEntryV3, KoloError>;
}
