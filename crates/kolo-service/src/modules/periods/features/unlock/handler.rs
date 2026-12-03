use super::command::UnlockPeriodCommand;
use super::validator::validate;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::REALM_PERIOD_MANAGE;
use kolo_core::KoloError;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct UnlockPeriodResponse {
    pub year: i32,
    pub month: i32,
    pub locked: bool,
}

#[async_trait]
impl Action for UnlockPeriodCommand {
    type Output = UnlockPeriodResponse;
    const NAME: &'static str = "periods.unlock";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_PERIOD_MANAGE)?;
        validate(&self)?;
        let actor = ctx.principal.actor_id.to_string();
        ctx.period_store()?
            .set_period_locked(ctx.tenant_id(), self.year, self.month, false, &actor)
            .await?;
        let locked = false;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(UnlockPeriodResponse {
            year: self.year,
            month: self.month,
            locked,
        })
    }
}
