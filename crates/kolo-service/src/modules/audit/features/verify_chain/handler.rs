use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::audit::AuditReport;
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::KoloError;

use super::command::VerifyChainCommand;

#[async_trait]
impl Action for VerifyChainCommand {
    type Output = AuditReport;
    const NAME: &'static str = "audit.verify_chain";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let (_, key) = ctx.hash_keys.resolve(None)?;
        let report = ctx
            .audit_store()?
            .audit_access_chain(ctx.tenant_id(), &key)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(report)
    }
}
