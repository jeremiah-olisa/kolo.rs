//! Additive facade over the v1 dispatcher.

use kolo_core::KoloError;
use serde_json::Value;

use crate::{feature_warnings, Ledger};

use super::constants::{OP_REVERSE_ENTRY, REQUIRED_OPERATIONS};
use super::ledger_reads::LedgerReads;
use super::ledger_status::LedgerStatus;
use super::post_builder::PostBuilder;

/// Additive facade over the v1 dispatcher.
pub struct LedgerV2 {
    pub inner: Ledger,
}

impl LedgerV2 {
    pub fn new(inner: Ledger) -> Self {
        Self { inner }
    }

    /// Delegate to v1 exactly as before. Unknown operations still surface the
    /// v1 `NotFound` error.
    pub async fn call(&self, operation: &str, request: Value) -> Result<Value, KoloError> {
        self.inner.call(operation, request).await
    }

    pub fn operations(&self) -> Vec<&'static str> {
        self.inner.operations()
    }

    /// Validate configuration and compare the registry with the operations the
    /// v2 facade needs. Missing operations are reported, not silently invented.
    pub fn ensure_ready(&self) -> Result<LedgerStatus, KoloError> {
        let config = self.inner.context().config.as_ref();
        config.validate()?;

        let operations = self.registered_operations();
        let missing_operations = missing_operations(&operations);
        let warnings = feature_warnings(config);
        let degraded = !warnings.is_empty() || !missing_operations.is_empty();

        Ok(LedgerStatus {
            status: status_label(degraded).to_owned(),
            ready: missing_operations.is_empty(),
            degraded,
            operations,
            missing_operations,
            warnings,
            audit_failure_is_fatal: config.audit_failure_is_fatal,
        })
    }

    /// Strict variant for startup checks: configuration errors and missing
    /// required operations both fail.
    pub fn ensure_ready_strict(&self) -> Result<LedgerStatus, KoloError> {
        let status = self.ensure_ready()?;
        if status.ready {
            return Ok(status);
        }
        Err(KoloError::NotFound(format!(
            "required operations are not registered: {}",
            status.missing_operations.join(", ")
        )))
    }

    /// Start a single-use journal-entry builder with an empty account registry.
    /// Use [`PostBuilder::with_accounts`] when the caller already loaded the
    /// chart of accounts from `accounts.list_accounts`.
    pub fn post(&self) -> PostBuilder {
        PostBuilder::new()
    }

    /// Start a builder with a known code -> account-id registry. The registry
    /// is supplied by the caller; the facade never creates an account.
    pub fn post_with_accounts<I, K, V>(&self, accounts: I) -> PostBuilder
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        PostBuilder::with_accounts(accounts)
    }

    /// One-object read facade. Each method delegates to the v1 operation and
    /// passes the request through unchanged.
    pub fn reads(&self) -> LedgerReads<'_> {
        LedgerReads::new(&self.inner)
    }

    /// Alias for the v1 reversal operation. The original entry is untouched:
    /// the ledger only appends a reversal.
    pub async fn void(
        &self,
        entry_id: impl Into<String>,
        reason: impl Into<String>,
    ) -> Result<Value, KoloError> {
        let request = reversal_request(entry_id.into(), reason.into());
        self.call(OP_REVERSE_ENTRY, request).await
    }

    /// The registry's operation names as owned strings for the status body.
    fn registered_operations(&self) -> Vec<String> {
        self.inner
            .operations()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect()
    }
}

/// Required operations absent from `operations`, in the required-list order.
fn missing_operations(operations: &[String]) -> Vec<String> {
    REQUIRED_OPERATIONS
        .iter()
        .filter(|required| !operations.iter().any(|operation| operation == *required))
        .map(|missing| (*missing).to_owned())
        .collect()
}

fn status_label(degraded: bool) -> &'static str {
    if degraded {
        crate::constants::STATUS_DEGRADED
    } else {
        crate::constants::STATUS_OK
    }
}

fn reversal_request(entry_id: String, reason: String) -> Value {
    serde_json::json!({
        "entryId": entry_id,
        "reason": reason,
    })
}
