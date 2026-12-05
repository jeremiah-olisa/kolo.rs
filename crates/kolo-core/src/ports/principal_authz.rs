use crate::records::Principal;
use crate::KoloError;

use super::Authz;

/// Permission held by a trusted wildcard principal.
///
/// The C ABI's `kolo_call` runs as the init principal, which carries this
/// permission so it keeps allow-all behaviour. Token principals never carry it;
/// they must hold the exact permission an action requires.
pub const WILDCARD_PERMISSION: &str = "*";

/// Authorization that trusts the permissions already carried by `Principal`.
///
/// Tokens are verified before a principal reaches this gate, so the permission
/// set is trusted exactly like the organisation and actor. There is no
/// allow-list to misconfigure and no empty-set wildcard: an empty permission
/// set denies everything (unlike [`super::StaticAuthz::allow_all`]).
#[derive(Clone, Debug, Default)]
pub struct PrincipalAuthz;

impl Authz for PrincipalAuthz {
    fn require(&self, principal: &Principal, permission: &str) -> Result<(), KoloError> {
        if principal.has_permission(WILDCARD_PERMISSION) || principal.has_permission(permission) {
            Ok(())
        } else {
            Err(KoloError::PermissionDenied(permission.to_owned()))
        }
    }
}
