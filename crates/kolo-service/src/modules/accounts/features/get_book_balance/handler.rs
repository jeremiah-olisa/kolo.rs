use super::command::GetBookBalanceQuery;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::{BalanceMode, BalanceQuery};
use kolo_core::records::{REALM_ACCOUNT_MANAGE, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId, Money};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct GetBookBalanceResponse {
    pub account_id: LedgerId,
    pub book_id: LedgerId,
    pub balance: Money,
}

#[async_trait]
impl Action for GetBookBalanceQuery {
    type Output = GetBookBalanceResponse;
    const NAME: &'static str = "accounts.get_book_balance";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_ACCOUNT_MANAGE)?;
        }
        let account_id = LedgerId::parse_dotnet_str(&self.account_id)
            .map_err(|_| KoloError::Validation("invalid account_id".into()))?;
        let book_id = LedgerId::parse_dotnet_str(&self.book_id)
            .map_err(|_| KoloError::Validation("invalid book_id".into()))?;
        let reading = ctx
            .read_store()?
            .read_balance(BalanceQuery {
                organisation_id: ctx.tenant_id(),
                book_id: Some(book_id),
                account_id,
                through_sequence: None,
                mode: BalanceMode::Authoritative,
            })
            .await
            .map_err(|error| match &error {
                KoloError::NotFound(_) => ctx.redact(error, "Account not found."),
                _ => error,
            })?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(GetBookBalanceResponse {
            account_id,
            book_id,
            balance: reading.natural_balance,
        })
    }
}
