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
