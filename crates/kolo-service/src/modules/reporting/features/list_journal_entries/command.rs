//! Transparent wrapper over the C#-compatible `JournalPageRequest`.

use kolo_core::reads::JournalPageRequest;
use serde::{Deserialize, Serialize};

/// Transparent wrapper so the local `Action` impl is legal (the request type
/// lives in `kolo-core`). The wire shape is exactly `JournalPageRequest`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct ListJournalEntriesQuery(pub JournalPageRequest);
