use crate::records::Principal;
use crate::KoloError;

/// Authorization port. The organisation scope always comes from `Principal`.
pub trait Authz: Send + Sync {
    fn require(&self, principal: &Principal, permission: &str) -> Result<(), KoloError>;
}
