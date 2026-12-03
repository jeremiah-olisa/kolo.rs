use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::{JournalEntryV3, REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId};

use super::command::EntryDetailQuery;

#[async_trait]
impl Action for EntryDetailQuery {
    type Output = JournalEntryV3;
    const NAME: &'static str = "reporting.journal_entry_detail";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let entry_id = LedgerId::parse_dotnet_str(&self.entry_id)
            .map_err(|_| KoloError::Validation("invalid entry_id".to_owned()))?;
        let entry = ctx
            .read_store()?
            .get_journal_entry(ctx.tenant_id(), entry_id)
            .await?
            .ok_or_else(|| KoloError::NotFound(format!("Journal entry {entry_id} not found.")))
            .map_err(|error| ctx.redact(error, "Journal entry not found."))?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(entry)
    }
}
