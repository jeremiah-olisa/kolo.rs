use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::REALM_PERIOD_MANAGE;
use kolo_core::KoloError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnsureFuturePeriodsCommand {
    #[serde(default)]
    pub months_ahead: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnsureFuturePeriodsResponse {
    pub months: Vec<(i32, i32)>,
}

#[async_trait]
impl Action for EnsureFuturePeriodsCommand {
    type Output = EnsureFuturePeriodsResponse;
    const NAME: &'static str = "periods.ensure_future";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_PERIOD_MANAGE)?;
        let months = self.months_ahead.unwrap_or(12).min(60);
        let actor = ctx.principal.actor_id.to_string();
        let months = ctx
            .period_store()?
            .ensure_future_periods(ctx.tenant_id(), months, &actor)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(EnsureFuturePeriodsResponse { months })
    }
}
