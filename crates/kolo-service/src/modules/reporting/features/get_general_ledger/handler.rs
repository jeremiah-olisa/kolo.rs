use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::GeneralLedgerRow;
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId};
use serde::Serialize;

use super::command::GeneralLedgerQuery;

#[derive(Clone, Debug, Serialize)]
pub struct GeneralLedgerResponse {
    pub lines: Vec<GeneralLedgerRow>,
}

#[async_trait]
impl Action for GeneralLedgerQuery {
    type Output = GeneralLedgerResponse;
    const NAME: &'static str = "reporting.general_ledger";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let account_id = LedgerId::parse_dotnet_str(&self.account_id)
            .map_err(|_| KoloError::Validation("invalid account_id".to_owned()))?;
        let book_id = self
            .book_id
            .as_deref()
            .map(LedgerId::parse_dotnet_str)
            .transpose()
            .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))?;
        let lines = ctx
            .read_store()?
            .general_ledger(
                ctx.tenant_id(),
                account_id,
                book_id,
                self.from_sequence,
                self.to_sequence,
            )
            .await
            .map_err(|error| match &error {
                KoloError::NotFound(_) => ctx.redact(error, "Account not found."),
                _ => error,
            })?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(GeneralLedgerResponse { lines })
    }
}
