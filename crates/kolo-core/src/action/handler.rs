use super::*;
use crate::KoloError;
use async_trait::async_trait;
use serde_json::Value;

/// Object-safe dispatcher boundary.
#[async_trait]
pub trait Handler: Send + Sync {
    async fn handle(&self, ctx: &ActionContext, request: Value) -> Result<Value, KoloError>;
}
