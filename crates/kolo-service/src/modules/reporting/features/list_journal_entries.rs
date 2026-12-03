//! Uniform read surface: filtered, keyset-paginated journal entries.
//!
//! This action deliberately reuses the C#-compatible `JournalPageRequest`
//! filter/cursor shape. New predicates (book, sequence, reversal, currency) are
//! additive; old clients keep working unchanged.

use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::{JournalPage, JournalPageRequest};
use kolo_core::records::{JournalEntryV3, REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::KoloError;
use serde::{Deserialize, Serialize};

/// Transparent wrapper so the local `Action` impl is legal (the request type
/// lives in `kolo-core`). The wire shape is exactly `JournalPageRequest`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct ListJournalEntriesQuery(pub JournalPageRequest);

#[async_trait]
impl Action for ListJournalEntriesQuery {
    type Output = JournalPage<JournalEntryV3>;
    const NAME: &'static str = "reporting.list_journal_entries";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }

        let page = ctx.read_store()?.list_journal_entries(self.0).await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(page)
    }
}
