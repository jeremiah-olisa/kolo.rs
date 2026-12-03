//! A single handler for a single kind.

use std::sync::Arc;

use async_trait::async_trait;
use kolo_core::KoloError;

use crate::{Job, JobKind};

/// A single handler for a single kind. Handlers receive only a [`Job`]; they
/// have no store, pool or ledger handle, so a handler must call the dispatcher
/// (or another explicit dependency) to do work.
#[async_trait]
pub trait JobHandler: Send + Sync {
    fn kind(&self) -> JobKind;

    fn supports(&self, kind: JobKind) -> bool {
        self.kind() == kind
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError>;
}

#[async_trait]
impl<T> JobHandler for Arc<T>
where
    T: JobHandler + ?Sized,
{
    fn kind(&self) -> JobKind {
        (**self).kind()
    }

    fn supports(&self, kind: JobKind) -> bool {
        (**self).supports(kind)
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        (**self).handle(job).await
    }
}
