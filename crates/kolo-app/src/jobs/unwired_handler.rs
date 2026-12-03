//! Placeholder handler for job kinds without an operational handler yet.

use kolo_core::KoloError;
use kolo_jobs::{Job, JobHandler, JobKind};

pub struct UnwiredJobHandler {
    kind: JobKind,
}

impl UnwiredJobHandler {
    pub fn new(kind: JobKind) -> Self {
        Self { kind }
    }
}

#[async_trait::async_trait]
impl JobHandler for UnwiredJobHandler {
    fn kind(&self) -> JobKind {
        self.kind
    }

    async fn handle(&self, _job: Job) -> Result<(), KoloError> {
        Err(KoloError::Config(format!(
            "job kind {:?} has no operational handler yet",
            self.kind
        )))
    }
}
