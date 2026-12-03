use super::command::EntryReferenceQuery;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::JournalEntryReferenceInfo;
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::KoloError;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct EntryReferenceResponse {
    pub entry: Option<JournalEntryReferenceInfo>,
}

#[async_trait]
impl Action for EntryReferenceQuery {
    type Output = EntryReferenceResponse;
    const NAME: &'static str = "journal.entry_reference";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        if self.reference.trim().is_empty() {
            return Err(KoloError::Validation("reference must not be empty".into()));
        }
        let entry = ctx
            .read_store()?
            .entry_reference(ctx.tenant_id(), self.reference.trim())
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(EntryReferenceResponse { entry })
    }
}
