use super::command::UpdateAccountCommand;
use super::validator::validate;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::REALM_ACCOUNT_MANAGE;
use kolo_core::KoloError;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct UpdateAccountResponse {
    pub updated: bool,
}

#[async_trait]
impl Action for UpdateAccountCommand {
    type Output = UpdateAccountResponse;
    const NAME: &'static str = "accounts.update_account";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_ACCOUNT_MANAGE)?;
        let validated = validate(&self)?;
        ctx.store
            .update_account(
                validated.account_id,
                ctx.tenant_id(),
                self.name.map(|v| v.trim().to_owned()),
                self.metadata_json,
                self.allow_negative_balance,
                self.allow_contra_normal_posting,
                validated.minimum_balance,
                validated.clear_minimum_balance,
                Some(ctx.principal.actor_id.to_string()),
            )
            .await
            .map_err(|error| match &error {
                KoloError::NotFound(_) => ctx.redact(error, "Account not found."),
                KoloError::Validation(_) => ctx.redact(
                    error,
                    "The account has journal postings; AllowNegativeBalance cannot be changed after the first posting.",
                ),
                _ => error,
            })?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(UpdateAccountResponse { updated: true })
    }
}
