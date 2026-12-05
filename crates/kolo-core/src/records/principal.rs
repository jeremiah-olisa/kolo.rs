use crate::domain::ids::LedgerId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Authenticated caller. The organisation is derived from the trusted auth
/// context, never from a request DTO field.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Principal {
    pub actor_id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub permissions: BTreeSet<String>,
}

impl Principal {
    pub fn new(actor_id: LedgerId, organisation_id: Option<LedgerId>) -> Self {
        Self {
            actor_id,
            organisation_id,
            permissions: BTreeSet::new(),
        }
    }

    pub fn with_permissions<I, S>(mut self, permissions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.permissions = permissions.into_iter().map(Into::into).collect();
        self
    }

    /// Exact grant, or a grant implied by a permission the caller already holds.
    ///
    /// The implication is deliberately one-way, mirroring the C#
    /// `ReadAuthorizationExtensions` sets: a principal that could act on the
    /// ledger keeps the read access that action depends on, but a read-only
    /// grant never implies a write or a read in another domain.
    pub fn has_permission(&self, permission: &str) -> bool {
        if self.permissions.contains(permission) {
            return true;
        }
        let implies = |sources: &[&str]| {
            sources
                .iter()
                .any(|source| self.permissions.contains(*source))
        };
        match permission {
            crate::constants::REALM_JOURNAL_READ => implies(&[
                crate::constants::REALM_JOURNAL_POST,
                crate::constants::REALM_JOURNAL_REVERSE,
                crate::constants::REALM_AUDIT_VIEW,
            ]),
            crate::constants::REALM_ACCOUNT_READ | crate::constants::REALM_BOOK_READ => implies(&[
                crate::constants::REALM_ACCOUNT_MANAGE,
                crate::constants::REALM_JOURNAL_POST,
                crate::constants::REALM_JOURNAL_REVERSE,
                crate::constants::REALM_AUDIT_VIEW,
            ]),
            _ => false,
        }
    }
}
