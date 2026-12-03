//! No-op handlers for every seeded kind.

use async_trait::async_trait;
use kolo_core::KoloError;

use crate::{Job, JobHandler, JobKind};

/// No-op handler used while the real action handlers are being wired. It
/// succeeds without touching the ledger, so the worker loop can run safely on
/// a fresh deployment.
#[derive(Clone, Copy, Debug)]
pub struct NoopJobHandler {
    kind: JobKind,
}

impl NoopJobHandler {
    pub fn new(kind: JobKind) -> Self {
        Self { kind }
    }
}

#[async_trait]
impl JobHandler for NoopJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, _job: Job) -> Result<(), KoloError> {
        Ok(())
    }
}

/// No-op handlers for every seeded kind. Registering these is what lets
/// `kolo-app` start the worker before the real feature handlers land.
pub fn noop_handlers() -> Vec<NoopJobHandler> {
    JobKind::ALL
        .iter()
        .copied()
        .map(NoopJobHandler::new)
        .collect()
}
