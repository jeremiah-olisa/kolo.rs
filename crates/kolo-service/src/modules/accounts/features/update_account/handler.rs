use super::command::UpdateAccountCommand;
use super::validator::validate;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::AccountPolicyUpdate;
use kolo_core::records::REALM_ACCOUNT_MANAGE;
use kolo_core::KoloError;

pub use super::response::UpdateAccountResponse;

#[async_trait]
impl Action for UpdateAccountCommand {
    type Output = UpdateAccountResponse;
    const NAME: &'static str = "accounts.update_account";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_ACCOUNT_MANAGE)?;
        let validated = validate(&self)?;
        let update = AccountPolicyUpdate {
            name: self.name.map(|value| value.trim().to_owned()),
            code: validated.code,
            parent_account_id: validated.parent_account_id.map(Some),
            metadata_json: self.metadata_json,
            allow_negative_balance: self.allow_negative_balance,
            allow_contra_normal_posting: self.allow_contra_normal_posting,
            minimum_balance: validated.minimum_balance,
            maximum_balance: validated.maximum_balance,
            minimum_transaction_amount: validated.minimum_transaction_amount,
            maximum_transaction_amount: validated.maximum_transaction_amount,
            allowed_posting_sides: validated.allowed_posting_sides,
            clear_minimum_balance: validated.clear_minimum_balance,
            clear_maximum_balance: validated.clear_maximum_balance,
            clear_minimum_transaction_amount: validated.clear_minimum_transaction_amount,
            clear_maximum_transaction_amount: validated.clear_maximum_transaction_amount,
        };
        ctx.store
            .update_account(
                validated.account_id,
                ctx.tenant_id(),
                update,
                Some(ctx.principal.actor_id.to_string()),
            )
            .await
            .map_err(|error| map_update_error(ctx, error))?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(UpdateAccountResponse { updated: true })
    }
}

fn map_update_error(ctx: &ActionContext, error: KoloError) -> KoloError {
    match &error {
        KoloError::NotFound(_) => ctx.redact(error, "Account not found."),
        KoloError::Validation(message) if message.contains("AllowNegativeBalance") => ctx.redact(
            error,
            "The account has journal postings; AllowNegativeBalance cannot be changed after the first posting.",
        ),
        _ => error,
    }
}
