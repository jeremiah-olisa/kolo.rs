use crate::domain::ids::LedgerId;

/// Identifier source. Day 1 replaces the scaffold implementation with UUIDv7
/// so IDs stay time-ordered; call sites already go through this port.
pub trait IdSource: Send + Sync {
    fn new_id(&self) -> LedgerId;
}
