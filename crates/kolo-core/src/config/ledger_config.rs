use super::*;
use serde::{Deserialize, Serialize};

/// Ledger configuration. `validate` is called at startup and by the Ledger
/// constructor. A configuration that could bypass an invariant is refused.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LedgerConfig {
    pub features: LedgerFeatures,
    pub multi_tenant: bool,
    /// Explicit double opt-in required before delegated authorization is
    /// accepted in multi-tenant mode.
    pub allow_delegated_authz: bool,
    /// Mirrors C# `LedgerOptions.AllowPostingToSystemAccounts`. A system
    /// account is a chart-of-accounts header shared by every organisation, so
    /// posting to one is refused unless the host opts in.
    pub allow_system_account_posting: bool,
    /// Mirrors C# `LedgerOptions.IncludeErrorDetails` (default `true`). When
    /// off, failure messages that embed account/entry identifiers are replaced
    /// by an identifier-free message of the same error kind.
    pub include_error_details: bool,
    /// Mirrors C# `LedgerOptions.RequireDistinctApprover` (default `false`).
    /// When on, every posting must name an approver that differs from the
    /// actor, and the actor must hold `approver_permission`.
    pub require_distinct_approver: bool,
    /// Mirrors C# `LedgerOptions.ReversalEnforcesNonNegativeBalance` (default
    /// `false`). When off, a reversal that would drive an account negative is
    /// accepted and annotated instead of refused.
    pub reversal_enforces_non_negative_balance: bool,
    /// Mirrors C# `LedgerOptions.AuditFailureIsFatal` (default `true`). When
    /// off, a failed audit write is logged and the business operation
    /// continues; when on it propagates and aborts the operation.
    pub audit_failure_is_fatal: bool,
    /// Mirrors C# `LedgerOptions.BookScopedBalanceChecks` (default `true`).
    /// When on and the entry names a book, the debit-sufficiency guard reads
    /// the account's balance in that book; when off it reads the account's
    /// balance across every book (the pre-0.2.1 behaviour).
    pub book_scoped_balance_checks: bool,
    /// Mirrors C# `LedgerOptions.UseTenantScopedLedger` (default `true`).
    /// Disabling it is the pre-0.2.1 single-tenant host: entries are written to
    /// the legacy null-organisation band and share one global hash chain.
    pub use_tenant_scoped_ledger: bool,
    /// Mirrors C# `LedgerOptions.ApproverPermission`, which defaults to
    /// `finance.journal.post`.
    pub approver_permission: String,
    pub schema: String,
    pub max_page_size: usize,
}

impl Default for LedgerConfig {
    fn default() -> Self {
        Self {
            features: LedgerFeatures::default(),
            multi_tenant: false,
            allow_delegated_authz: false,
            allow_system_account_posting: false,
            include_error_details: true,
            require_distinct_approver: false,
            reversal_enforces_non_negative_balance: false,
            audit_failure_is_fatal: true,
            book_scoped_balance_checks: true,
            use_tenant_scoped_ledger: true,
            approver_permission: crate::constants::DEFAULT_APPROVER_PERMISSION.to_owned(),
            schema: crate::constants::DEFAULT_SCHEMA.to_owned(),
            max_page_size: 100,
        }
    }
}

impl LedgerConfig {
    pub fn validate(&self) -> Result<(), crate::KoloError> {
        if self.schema.trim().is_empty() {
            return Err(crate::KoloError::Config("schema must not be empty".into()));
        }
        if self.max_page_size == 0 {
            return Err(crate::KoloError::Config(
                "max_page_size must be greater than zero".into(),
            ));
        }
        if !self.use_tenant_scoped_ledger && self.multi_tenant {
            return Err(crate::KoloError::Config(
                "use_tenant_scoped_ledger=false is incompatible with multi_tenant=true".into(),
            ));
        }
        if self.multi_tenant && !self.features.permission_enforcement && !self.allow_delegated_authz
        {
            return Err(crate::KoloError::Config(
                "permission_enforcement=false in multi_tenant mode requires \
                 allow_delegated_authz=true"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Structured profile for `/health` and `LedgerStatus`.
    pub fn feature_status(&self) -> serde_json::Value {
        serde_json::json!({
            "profile": self.features,
            "disabled": self.features.disabled(),
            "degraded": self.features.is_degraded(),
            "multi_tenant": self.multi_tenant,
            "allow_delegated_authz": self.allow_delegated_authz,
        })
    }
}
