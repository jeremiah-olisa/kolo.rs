use super::*;
use crate::records::Principal;
use crate::KoloError;
use std::collections::BTreeSet;

/// Explicit allow-list authorization for tests and single-tenant embedding.
#[derive(Clone, Debug, Default)]
pub struct StaticAuthz {
    pub granted: BTreeSet<String>,
}

impl StaticAuthz {
    pub fn allow_all() -> Self {
        Self {
            granted: BTreeSet::new(),
        }
    }

    pub fn allow<I, S>(permissions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            granted: permissions.into_iter().map(Into::into).collect(),
        }
    }
}

impl Authz for StaticAuthz {
    fn require(&self, principal: &Principal, permission: &str) -> Result<(), KoloError> {
        if self.granted.is_empty() || principal.has_permission(permission) {
            Ok(())
        } else {
            Err(KoloError::PermissionDenied(permission.to_owned()))
        }
    }
}
