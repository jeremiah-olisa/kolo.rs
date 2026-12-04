//! Atomic operational counters for [`crate::PostgresStore`].

use std::sync::atomic::{AtomicU64, Ordering};

/// Retry, timeout, conflict, and deadlock counters exposed by [`crate::PostgresStore`].
#[derive(Debug, Default)]
pub struct StoreMetrics {
    retries: AtomicU64,
    timeouts: AtomicU64,
    conflicts: AtomicU64,
    deadlocks: AtomicU64,
}

impl StoreMetrics {
    pub fn record_retry(&self) {
        self.retries.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_timeout(&self) {
        self.timeouts.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_conflict(&self) {
        self.conflicts.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_deadlock(&self) {
        self.deadlocks.fetch_add(1, Ordering::Relaxed);
    }

    pub fn retries(&self) -> u64 {
        self.retries.load(Ordering::Relaxed)
    }

    pub fn timeouts(&self) -> u64 {
        self.timeouts.load(Ordering::Relaxed)
    }

    pub fn conflicts(&self) -> u64 {
        self.conflicts.load(Ordering::Relaxed)
    }

    pub fn deadlocks(&self) -> u64 {
        self.deadlocks.load(Ordering::Relaxed)
    }
}
