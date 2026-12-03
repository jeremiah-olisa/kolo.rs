use crate::domain::ids::LedgerId;
use crate::records::Principal;

pub fn actor(actor_id: LedgerId) -> Principal {
    Principal::new(actor_id, None)
}
