use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::JournalPage;
use kolo_core::records::{JournalEntryV3, REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::KoloError;

use super::command::ListJournalEntriesQuery;

#[async_trait]
impl Action for ListJournalEntriesQuery {
    type Output = JournalPage<JournalEntryV3>;
    const NAME: &'static str = "reporting.list_journal_entries";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }

        // The tenant is authoritative: a caller cannot widen the page to another
        // tenant by supplying (or omitting) organisation_id in the filter.
        let mut request = self.0;
        request.filter.organisation_id = ctx.tenant_id();
        let page = ctx.read_store()?.list_journal_entries(request).await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(page)
    }
}
