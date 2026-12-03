use super::command::CreateBookCommand;
use super::validator::validate;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::BookRow;
use kolo_core::records::REALM_ACCOUNT_MANAGE;
use kolo_core::KoloError;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct CreateBookResponse {
    pub book: BookRow,
}

#[async_trait]
impl Action for CreateBookCommand {
    type Output = CreateBookResponse;
    const NAME: &'static str = "books.create";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_ACCOUNT_MANAGE)?;
        validate(&self)?;
        let actor = ctx.principal.actor_id.to_string();
        let book = ctx
            .period_store()?
            .create_book(
                ctx.tenant_id(),
                self.code.trim().to_owned(),
                self.name.trim().to_owned(),
                self.currency.unwrap_or_else(|| "NGN".to_owned()),
                &actor,
            )
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(CreateBookResponse { book })
    }
}
