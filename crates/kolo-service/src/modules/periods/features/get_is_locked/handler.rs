use super::command::IsLockedQuery;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::{REALM_PERIOD_MANAGE, REALM_REPORT_READ};
use kolo_core::KoloError;
use serde::Serialize;
#[derive(Clone, Debug, Serialize)]
pub struct IsLockedResponse {
    pub year: i32,
    pub month: i32,
    pub locked: bool,
}
#[async_trait]
impl Action for IsLockedQuery {
    type Output = IsLockedResponse;
    const NAME: &'static str = "periods.is_locked";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_PERIOD_MANAGE)?;
        }
        let locked = ctx
            .period_store()?
            .is_period_locked(ctx.tenant_id(), self.year, self.month)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(IsLockedResponse {
            year: self.year,
            month: self.month,
            locked,
        })
    }
}
