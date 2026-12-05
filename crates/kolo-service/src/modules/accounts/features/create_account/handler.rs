use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::{Account, NewAccount, REALM_ACCOUNT_MANAGE};
use kolo_core::{KoloError, LedgerId};

use super::command::CreateAccountCommand;
use super::mapper::to_response;
use super::validator::validate;

pub use super::response::CreateAccountResponse;

#[async_trait]
impl Action for CreateAccountCommand {
    type Output = CreateAccountResponse;
    const NAME: &'static str = "accounts.create_account";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        validate(&self)?;
        ctx.require(REALM_ACCOUNT_MANAGE)?;

        let account = self.persist(ctx).await?;

        ctx.record_audit("accounts.create_account", "success")
            .await?;

        Ok(to_response(account))
    }
}

impl CreateAccountCommand {
    /// Store work for the action. The tenant and id come from the trusted
    /// context, never from the command.
    async fn persist(self, ctx: &ActionContext) -> Result<Account, KoloError> {
        let new = NewAccount {
            id: ctx.new_id(),
            organisation_id: ctx.tenant_id(),
            code: self.code,
            name: self.name,
            account_type: self.account_type,
            created_by_user_id: Some(ctx.principal.actor_id.to_string()),
            currency: self.currency,
            parent_account_id: self
                .parent_account_id
                .as_deref()
                .map(LedgerId::parse_dotnet_str)
                .transpose()
                .map_err(|_| KoloError::Validation("invalid parentAccountId".to_owned()))?,
            metadata_json: self.metadata_json,
            allow_negative_balance: self.allow_negative_balance,
            allow_contra_normal_posting: self.allow_contra_normal_posting,
            minimum_balance: self.minimum_balance,
            maximum_balance: self.maximum_balance,
            minimum_transaction_amount: self.minimum_transaction_amount,
            maximum_transaction_amount: self.maximum_transaction_amount,
            allowed_posting_sides: self.allowed_posting_sides,
        };

        ctx.store.create_account(new).await
    }
}
