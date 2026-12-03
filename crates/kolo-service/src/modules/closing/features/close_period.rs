use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::REALM_PERIOD_MANAGE;
use kolo_core::KoloError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosePeriodCommand {
    pub year: i32,
    pub month: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClosePeriodResponse {
    pub year: i32,
    pub month: i32,
    pub locked: bool,
}

#[async_trait]
impl Action for ClosePeriodCommand {
    type Output = ClosePeriodResponse;
    const NAME: &'static str = "closing.close_period";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_PERIOD_MANAGE)?;
        let actor = ctx.principal.actor_id.to_string();
        let locked = ctx
            .period_store()?
            .close_period(ctx.tenant_id(), self.year, self.month, &actor)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(ClosePeriodResponse {
            year: self.year,
            month: self.month,
            locked,
        })
    }
}
