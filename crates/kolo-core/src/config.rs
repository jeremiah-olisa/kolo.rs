use serde::{Deserialize, Serialize};

/// Runtime opt-out flags. Every flag defaults to **on**.
///
/// These are not a plugin system and cannot remove invariants. See
/// `kolo-archtests` A13 before adding a flag.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LedgerFeatures {
    pub access_log: bool,
    pub permission_enforcement: bool,
    pub period_enforcement: bool,
    pub audit_chain_verify_endpoint: bool,
    pub idempotency: bool,
}

impl Default for LedgerFeatures {
    fn default() -> Self {
        Self {
            access_log: true,
            permission_enforcement: true,
            period_enforcement: true,
            audit_chain_verify_endpoint: true,
            idempotency: true,
        }
    }
}

impl LedgerFeatures {
    /// Names of flags that were explicitly turned off. Used for startup WARN
    /// and `LedgerStatus`; never used to bypass an invariant.
    pub fn disabled(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if !self.access_log {
            out.push("access_log");
        }
        if !self.permission_enforcement {
            out.push("permission_enforcement");
        }
        if !self.period_enforcement {
            out.push("period_enforcement");
        }
        if !self.audit_chain_verify_endpoint {
            out.push("audit_chain_verify_endpoint");
        }
        if !self.idempotency {
            out.push("idempotency");
        }
        out
    }

    pub fn is_degraded(&self) -> bool {
        !self.disabled().is_empty()
    }
}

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
            approver_permission: "finance.journal.post".to_owned(),
            schema: "finance".to_owned(),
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
