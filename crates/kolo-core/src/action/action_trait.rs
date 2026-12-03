use super::*;
use crate::KoloError;
use async_trait::async_trait;
use serde::Serialize;

/// One action = one use case. `execute` must be slim orchestration; database
/// work belongs in private methods on the implementing command.
#[async_trait]
pub trait Action: Sized + Send {
    type Output: Serialize + Send;
    const NAME: &'static str;

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError>;
}
