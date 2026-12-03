use super::*;
use crate::records::AuditEvent;
use crate::KoloError;
use async_trait::async_trait;
use std::sync::Mutex;

/// Deterministic in-memory audit sink for conformance and unit tests.
#[derive(Debug, Default)]
pub struct RecordingAuditSink {
    events: Mutex<Vec<AuditEvent>>,
}

impl RecordingAuditSink {
    pub fn events(&self) -> Vec<AuditEvent> {
        self.events.lock().expect("audit mutex poisoned").clone()
    }
}

#[async_trait]
impl AuditSink for RecordingAuditSink {
    async fn record(&self, event: AuditEvent) -> Result<(), KoloError> {
        self.events
            .lock()
            .map_err(|_| KoloError::Store("audit sink poisoned".into()))?
            .push(event);
        Ok(())
    }
}
