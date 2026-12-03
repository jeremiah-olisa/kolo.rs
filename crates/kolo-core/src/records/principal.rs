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

    pub fn has_permission(&self, permission: &str) -> bool {
        self.permissions.contains(permission)
    }
}
