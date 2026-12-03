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
        if let Some(filter) = self.metadata_filter.as_deref() {
            let parsed: serde_json::Value = serde_json::from_str(filter).map_err(|error| {
                KoloError::Validation(format!("metadataFilter must be valid JSON: {error}"))
            })?;
            if !parsed.is_object() {
                return Err(KoloError::Validation(
                    "metadataFilter must be a JSON object".to_owned(),
                ));
            }
        }
        let accounts = ctx
            .read_store()?
            .list_accounts(ctx.tenant_id(), self.metadata_filter.as_deref())
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(ListAccountsResponse { accounts })
    }
}
