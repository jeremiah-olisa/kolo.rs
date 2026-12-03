use super::command::ListBooksQuery;
use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::BookRow;
use kolo_core::records::{REALM_ACCOUNT_MANAGE, REALM_REPORT_READ};
use kolo_core::KoloError;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct ListBooksResponse {
    pub books: Vec<BookRow>,
}

#[async_trait]
impl Action for ListBooksQuery {
    type Output = ListBooksResponse;
    const NAME: &'static str = "books.list";
    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_ACCOUNT_MANAGE)?;
        }
        let books = ctx.period_store()?.list_books(ctx.tenant_id()).await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(ListBooksResponse { books })
    }
}
