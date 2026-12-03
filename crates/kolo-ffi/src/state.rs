use std::sync::{Arc, OnceLock};

use kolo_service::Ledger;

/// Process-wide runtime and the ledger it serves.
pub(crate) struct State {
    pub(crate) runtime: tokio::runtime::Runtime,
    pub(crate) ledger: Arc<Ledger>,
}

/// The single ledger `kolo_init` installs.
pub(crate) static STATE: OnceLock<State> = OnceLock::new();
