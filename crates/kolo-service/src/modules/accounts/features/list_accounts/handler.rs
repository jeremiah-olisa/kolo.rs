use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::AccountRow;
use kolo_core::records::{REALM_ACCOUNT_MANAGE, REALM_REPORT_READ};
use kolo_core::KoloError;
use serde::Serialize;

use super::command::ListAccountsQuery;

#[derive(Clone, Debug, Serialize)]
pub struct ListAccountsResponse {
    pub accounts: Vec<AccountRow>,
}

#[async_trait]
impl Action for ListAccountsQuery {
    type Output = ListAccountsResponse;
    const NAME: &'static str = "accounts.list_accounts";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_ACCOUNT_MANAGE)?;
        }
        let accounts = ctx.read_store()?.list_accounts(ctx.tenant_id()).await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(ListAccountsResponse { accounts })
    }
}
