//! The single operation registry: modules register actions, callers dispatch.

use std::collections::BTreeMap;
use std::sync::Arc;

use kolo_core::{Action, ActionContext, ActionHandler, Handler, KoloError};
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The modular monolith: one registry, one dispatcher, modules inside.
pub struct Ledger {
    handlers: BTreeMap<&'static str, Arc<dyn Handler>>,
    context: ActionContext,
}

impl Ledger {
    pub fn new(context: ActionContext) -> Result<Self, KoloError> {
        context.config.validate()?;
        Ok(Self {
            handlers: BTreeMap::new(),
            context,
        })
    }

    pub fn register<A>(&mut self)
    where
        A: Action + DeserializeOwned + Send + Sync + 'static,
    {
        self.handlers
            .insert(A::NAME, Arc::new(ActionHandler::<A>::default()));
    }

    /// Clone the registry with a different trusted principal. Used by the
    /// transport after it verifies a bearer token; the request body is never
    /// consulted for tenant or identity.
    pub fn with_principal(&self, principal: kolo_core::Principal) -> Self {
        let mut context = self.context.clone();
        context.principal = principal;
        Self {
            handlers: self.handlers.clone(),
            context,
        }
    }

    pub fn operations(&self) -> Vec<&'static str> {
        self.handlers.keys().copied().collect()
    }

    pub fn context(&self) -> &ActionContext {
        &self.context
    }

    pub async fn call(&self, operation: &str, request: Value) -> Result<Value, KoloError> {
        let handler = self.handler(operation)?;
        handler.handle(&self.context, request).await
    }

    /// Resolve one registered action, preserving the v1 `NotFound` contract for
    /// an unknown operation name.
    fn handler(&self, operation: &str) -> Result<&Arc<dyn Handler>, KoloError> {
        self.handlers
            .get(operation)
            .ok_or_else(|| KoloError::NotFound(operation.to_owned()))
    }
}
