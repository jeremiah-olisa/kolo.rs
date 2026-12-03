use std::sync::Arc;

use kolo_service::Ledger;

use crate::auth_config::AuthConfig;

/// Cloned router state: the finished ledger plus optional bearer auth.
#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) ledger: Arc<Ledger>,
    pub(crate) auth: Option<Arc<AuthConfig>>,
}
