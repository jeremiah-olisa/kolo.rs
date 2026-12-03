use crate::domain::time::Timestamp;

/// Wall clock. Handlers must receive time from this port, never call
/// `SystemTime::now` / `Utc::now` directly.
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}
