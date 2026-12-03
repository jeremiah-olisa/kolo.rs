//! Postgres-backed audit sink.

use kolo_core::ports::AuditSink;
use kolo_core::records::AuditEvent;
use kolo_core::KoloError;
use kolo_store_postgres::PostgresStore;

/// Appends audit events to the ledger's hash-chained audit table.
pub struct PostgresAuditSink {
    store: PostgresStore,
    key: Vec<u8>,
}

impl PostgresAuditSink {
    pub fn new(store: PostgresStore, key: Vec<u8>) -> Self {
        Self { store, key }
    }
}

#[async_trait::async_trait]
impl AuditSink for PostgresAuditSink {
    async fn record(&self, event: AuditEvent) -> Result<(), KoloError> {
        self.store.append_audit(&event, &self.key).await
    }
}
