use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::KoloError;
use serde::{Deserialize, Serialize};

use super::command::NextSequenceQuery;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct NextSequenceResponse {
    pub sequence_number: i64,
}

#[async_trait]
impl Action for NextSequenceQuery {
    type Output = NextSequenceResponse;
    const NAME: &'static str = "journal.next_sequence_number";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let sequence_number = ctx
            .read_store()?
            .next_sequence_number(ctx.tenant_id())
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(NextSequenceResponse { sequence_number })
    }
}
