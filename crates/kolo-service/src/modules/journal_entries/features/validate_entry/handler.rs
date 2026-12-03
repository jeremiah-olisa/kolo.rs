use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::REALM_JOURNAL_POST;
use kolo_core::KoloError;
use serde::Serialize;

use super::command::ValidateEntryCommand;
use super::validator::validate_entry;

#[derive(Clone, Debug, Serialize)]
pub struct ValidateEntryResponse {
    pub valid: bool,
    pub lines: usize,
}

#[async_trait]
impl Action for ValidateEntryCommand {
    type Output = ValidateEntryResponse;
    const NAME: &'static str = "journal.validate_entry";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_JOURNAL_POST)?;
        let validated = validate_entry(&self)?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(ValidateEntryResponse {
            valid: true,
            lines: validated.lines.len(),
        })
    }
}
