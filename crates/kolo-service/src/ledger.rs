//! The single operation registry: modules register actions, callers dispatch.

use std::collections::BTreeMap;
use std::sync::Arc;

use kolo_core::{Action, ActionContext, ActionHandler, Handler, KoloError};
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The modular monolith: one registry, one dispatcher, modules inside.
pub struct Ledger {
    /// Registered action handlers, keyed by each action's operation name.
    handlers: BTreeMap<&'static str, Arc<dyn Handler>>,
    /// Shared execution context, including trusted identity and configuration.
    context: ActionContext,
}

impl Ledger {
    /// Create an empty ledger with the supplied context after validating its configuration.
    pub fn new(context: ActionContext) -> Result<Self, KoloError> {
        context.config.validate()?;
        Ok(Self {
            handlers: BTreeMap::new(),
            context,
        })
    }

    /// Register an action so requests using its operation name can be dispatched.
    ///
    /// Registering an action with an already-used name replaces its handler.
    pub fn register<A>(&mut self)
    where
        A: Action + DeserializeOwned + Send + Sync + 'static,
    {
        self.handlers
            .insert(A::NAME, Arc::new(ActionHandler::<A>::default()));
    }

    /// Clone this ledger with a different trusted principal.
    ///
    /// The transport uses this after verifying a bearer token. The request
    /// body is never consulted for tenant or identity, and handlers are shared
    /// with the original ledger.
    pub fn with_principal(&self, principal: kolo_core::Principal) -> Self {
        let mut context = self.context.clone();
        context.principal = principal;
        Self {
            handlers: self.handlers.clone(),
            context,
        }
    }

    /// Return the registered operation names in sorted order.
    pub fn operations(&self) -> Vec<&'static str> {
        self.handlers.keys().copied().collect()
    }

    /// Borrow the context used when executing actions.
    pub fn context(&self) -> &ActionContext {
        &self.context
    }

    /// Dispatch a JSON request to the handler registered for `operation`.
    pub async fn call(&self, operation: &str, request: Value) -> Result<Value, KoloError> {
        let handler = self.handler(operation)?;
        handler.handle(&self.context, request).await
    }

    /// Look up a registered handler, returning `NotFound` for an unknown operation.
    fn handler(&self, operation: &str) -> Result<&Arc<dyn Handler>, KoloError> {
        self.handlers
            .get(operation)
            .ok_or_else(|| KoloError::NotFound(operation.to_owned()))
    }
}
