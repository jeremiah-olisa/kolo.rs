use super::command::ReconcileBooksQuery;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::ReconciliationReport;
use kolo_core::records::{REALM_ACCOUNT_MANAGE, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId};

#[async_trait]
impl Action for ReconcileBooksQuery {
    type Output = ReconciliationReport;
    const NAME: &'static str = "books.reconcile";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_ACCOUNT_MANAGE)?;
        }
        let source = LedgerId::parse_dotnet_str(&self.source_book_id)
            .map_err(|_| KoloError::Validation("invalid source_book_id".into()))?;
        let target = LedgerId::parse_dotnet_str(&self.target_book_id)
            .map_err(|_| KoloError::Validation("invalid target_book_id".into()))?;
        let report = ctx
            .read_store()?
            .reconcile_books(ctx.tenant_id(), source, target)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(report)
    }
}
