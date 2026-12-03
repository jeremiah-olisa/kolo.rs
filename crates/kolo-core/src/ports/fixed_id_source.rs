use super::*;
use crate::domain::ids::LedgerId;
use std::sync::Mutex;

#[derive(Debug)]
pub struct FixedIdSource {
    next: Mutex<u64>,
}

impl Default for FixedIdSource {
    fn default() -> Self {
        Self {
            next: Mutex::new(1),
        }
    }
}

impl IdSource for FixedIdSource {
    fn new_id(&self) -> LedgerId {
        let value = {
            let mut next = self.next.lock().expect("id mutex poisoned");
            let value = *next;
            *next += 1;
            value
        };
        let mut bytes = [0u8; 16];
        bytes[8..].copy_from_slice(&value.to_be_bytes());
        LedgerId::from_bytes(bytes)
    }
}
