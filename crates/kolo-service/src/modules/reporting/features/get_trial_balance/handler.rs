use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::TrialBalanceRow;
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId};
use serde::Serialize;

use super::command::TrialBalanceQuery;

#[derive(Clone, Debug, Serialize)]
pub struct TrialBalanceResponse {
    pub accounts: Vec<TrialBalanceRow>,
}

#[async_trait]
impl Action for TrialBalanceQuery {
    type Output = TrialBalanceResponse;
    const NAME: &'static str = "reporting.trial_balance";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let book_id = self
            .book_id
            .as_deref()
            .map(LedgerId::parse_dotnet_str)
            .transpose()
            .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))?;
        let accounts = ctx
            .read_store()?
            .trial_balance(ctx.tenant_id(), book_id)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(TrialBalanceResponse { accounts })
    }
}
