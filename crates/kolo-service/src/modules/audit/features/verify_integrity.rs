use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::audit::AuditReport;
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::KoloError;
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VerifyIntegrityCommand {
    #[serde(default)]
    pub organisation_id: Option<String>,
}

#[async_trait]
impl Action for VerifyIntegrityCommand {
    type Output = AuditReport;
    const NAME: &'static str = "audit.verify_integrity";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let (_, key) = ctx.hash_keys.resolve(None)?;
        let report = ctx
            .audit_store()?
            .audit_integrity(ctx.tenant_id(), &key)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(report)
    }
}
