use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::{Account, NewAccount, REALM_ACCOUNT_MANAGE};
use kolo_core::{AccountType, KoloError, LedgerId, Timestamp};
use serde::Serialize;

use super::command::CreateAccountCommand;
use super::mapper::to_response;
use super::validator::validate;

/// Result of a successful account creation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateAccountResponse {
    pub id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub is_system: bool,
    #[serde(with = "kolo_core::records::serde_guid_opt")]
    pub parent_account_id: Option<LedgerId>,
    pub metadata_json: Option<String>,
    pub allow_negative_balance: bool,
    pub allow_contra_normal_posting: bool,
    pub minimum_balance: Option<kolo_core::Money>,
    pub created_at: Timestamp,
}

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
        };

        ctx.store.create_account(new).await
    }
}
