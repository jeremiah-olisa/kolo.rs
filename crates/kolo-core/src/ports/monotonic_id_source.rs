use super::*;
use crate::domain::ids::LedgerId;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Scaffold ID source: monotonic, process-local, no randomness. Not UUIDv7.
/// Day 1 replaces this with a spec-compliant UUIDv7 source.
#[derive(Debug)]
pub struct MonotonicIdSource {
    prefix: [u8; 8],
    counter: AtomicU64,
}

impl Default for MonotonicIdSource {
    fn default() -> Self {
        // The prefix must be unique per *process*: the counter restarts at 1 in
        // every process, so a time-only prefix makes two doors started in the
        // same clock tick generate identical ids (a duplicate-key 500 on the
        // first write of each). RandomState is seeded from OS entropy, and the
        // pid plus the current instant make a collision between live processes
        // negligible even if the entropy source were degraded.
        use std::hash::{BuildHasher, Hasher};

        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        hasher.write_u128(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        Self {
            prefix: hasher.finish().to_le_bytes(),
            counter: AtomicU64::new(1),
        }
    }
}

impl IdSource for MonotonicIdSource {
    fn new_id(&self) -> LedgerId {
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&self.prefix);
        bytes[8..].copy_from_slice(&self.counter.fetch_add(1, Ordering::SeqCst).to_be_bytes());
        LedgerId::from_bytes(bytes)
    }
}
