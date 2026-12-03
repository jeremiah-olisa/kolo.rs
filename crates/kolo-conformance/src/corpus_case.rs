//! One line of the append-only C# oracle corpus.

use kolo_core::hash::JournalEntryV3;
use serde::Deserialize;

/// One line of the append-only C# oracle corpus.
///
/// `key_hex` is hex encoded so the corpus stays valid JSON; `entry` deserializes
/// directly into the core protocol type, so no transport shim can drift from
/// the real preimage.
#[derive(Clone, Debug, Deserialize)]
pub struct CorpusCase {
    pub name: String,
    pub key_hex: String,
    pub expected_hash_hex: String,
    pub entry: JournalEntryV3,
}
