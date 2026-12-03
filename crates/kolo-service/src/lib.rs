//! The modular monolith. One registry, one dispatcher, modules inside.

pub mod modules;
pub mod v2;

use std::collections::BTreeMap;
use std::sync::Arc;

use kolo_core::{Action, ActionContext, ActionHandler, Handler, KoloError, LedgerConfig};
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Returns one structured warning per disabled runtime feature flag.
pub fn feature_warnings(config: &LedgerConfig) -> Vec<String> {
    config
        .features
        .disabled()
        .into_iter()
        .map(|flag| {
            format!("WARN kolo feature disabled: {flag}; LedgerStatus will report degraded=true")
        })
        .collect()
}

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
        let handler = self
            .handlers
            .get(operation)
            .ok_or_else(|| KoloError::NotFound(operation.to_owned()))?;
        handler.handle(&self.context, request).await
    }
}

/// Build the default ledger from compile-time features. Disabling a Cargo
/// feature removes its operations from this registry and from OpenAPI.
pub fn default_ledger(context: ActionContext) -> Result<Ledger, KoloError> {
    let mut ledger = Ledger::new(context)?;

    #[cfg(feature = "accounts")]
    modules::accounts::AccountsModule::register(&mut ledger);

    #[cfg(feature = "journal")]
    modules::journal_entries::JournalEntriesModule::register(&mut ledger);

    #[cfg(feature = "reporting")]
    modules::reporting::ReportingModule::register(&mut ledger);

    #[cfg(feature = "audit")]
    modules::audit::AuditModule::register(&mut ledger);

    #[cfg(feature = "periods")]
    modules::periods::PeriodsModule::register(&mut ledger);

    #[cfg(feature = "closing")]
    modules::closing::ClosingModule::register(&mut ledger);

    #[cfg(feature = "books")]
    modules::books::BooksModule::register(&mut ledger);

    Ok(ledger)
}
