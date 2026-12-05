//! Process-wide runtime and the ledger it serves.

use std::sync::{Arc, OnceLock};

use kolo_service::Ledger;

/// Process-wide runtime and the ledger it serves.
///
/// `Runtime` and `Arc<Ledger>` are both `Send + Sync`, so concurrent callers
/// may share the state without a lock around the ledger itself.
pub(crate) struct State {
    pub(crate) runtime: tokio::runtime::Runtime,
    pub(crate) ledger: Arc<Ledger>,
}

/// The single ledger `kolo_init` installs.
pub(crate) static STATE: OnceLock<State> = OnceLock::new();

/// Compile-time proof that the shared state stays thread-safe.
const _: fn() = || {
    fn assert_sync<T: Sync>() {}
    assert_sync::<State>();
};
