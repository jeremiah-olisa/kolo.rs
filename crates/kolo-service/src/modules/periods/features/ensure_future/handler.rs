use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::REALM_PERIOD_MANAGE;
use kolo_core::KoloError;

use super::command::EnsureFuturePeriodsCommand;
use super::response::EnsureFuturePeriodsResponse;
use super::validator::months_ahead;

#[async_trait]
impl Action for EnsureFuturePeriodsCommand {
    type Output = EnsureFuturePeriodsResponse;
    const NAME: &'static str = "periods.ensure_future";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_PERIOD_MANAGE)?;
        let months = months_ahead(self.months_ahead);
        let actor = ctx.principal.actor_id.to_string();
        let months = ctx
            .period_store()?
            .ensure_future_periods(ctx.tenant_id(), months, &actor)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(EnsureFuturePeriodsResponse { months })
    }
}
