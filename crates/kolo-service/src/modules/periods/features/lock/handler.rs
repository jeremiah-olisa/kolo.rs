use super::command::LockPeriodCommand;
use super::validator::validate;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::REALM_PERIOD_MANAGE;
use kolo_core::KoloError;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct LockPeriodResponse {
    pub year: i32,
    pub month: i32,
    pub locked: bool,
}

#[async_trait]
impl Action for LockPeriodCommand {
    type Output = LockPeriodResponse;
    const NAME: &'static str = "periods.lock";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_PERIOD_MANAGE)?;
        validate(&self)?;
        let actor = ctx.principal.actor_id.to_string();
        let locked = {
            ctx.period_store()?
                .set_period_locked(ctx.tenant_id(), self.year, self.month, true, &actor)
                .await?
        };
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(LockPeriodResponse {
            year: self.year,
            month: self.month,
            locked,
        })
    }
}
