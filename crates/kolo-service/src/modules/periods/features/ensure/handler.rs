use super::command::EnsurePeriodCommand;
use super::validator::validate;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::REALM_PERIOD_MANAGE;
use kolo_core::KoloError;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct EnsurePeriodResponse {
    pub year: i32,
    pub month: i32,
    pub locked: bool,
}

#[async_trait]
impl Action for EnsurePeriodCommand {
    type Output = EnsurePeriodResponse;
    const NAME: &'static str = "periods.ensure";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_PERIOD_MANAGE)?;
        validate(&self)?;
        let actor = ctx.principal.actor_id.to_string();
        let locked = {
            ctx.period_store()?
                .ensure_period(ctx.tenant_id(), self.year, self.month, &actor)
                .await?;
            false
        };
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(EnsurePeriodResponse {
            year: self.year,
            month: self.month,
            locked,
        })
    }
}
