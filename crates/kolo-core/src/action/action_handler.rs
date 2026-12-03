use super::*;
use crate::KoloError;
use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::marker::PhantomData;

/// Adapter that turns a typed `Action` into a JSON handler. Transports only
/// ever see this trait, so they cannot reach the store directly.
pub struct ActionHandler<A> {
    _marker: PhantomData<A>,
}

impl<A> Default for ActionHandler<A> {
    fn default() -> Self {
        Self {
            _marker: PhantomData,
        }
    }
}

#[async_trait]
impl<A> Handler for ActionHandler<A>
where
    A: Action + DeserializeOwned + Send + Sync + 'static,
{
    async fn handle(&self, ctx: &ActionContext, request: Value) -> Result<Value, KoloError> {
        let command: A = serde_json::from_value(request)?;
        let output = command.execute(ctx).await?;
        Ok(serde_json::to_value(output)?)
    }
}
