//! Postgres-backed audit sink for the in-process ledger.

use async_trait::async_trait;
use kolo_core::ports::AuditSink;
use kolo_core::records::AuditEvent;
use kolo_core::KoloError;
use kolo_store_postgres::PostgresStore;

/// Appends audit events to the ledger's hash-chained audit table.
///
/// This mirrors the server's sink exactly; the server owns its own copy in the
/// binary composition root, and a standalone crate cannot depend on a binary's
/// private module.
pub(crate) struct PostgresAuditSink {
    store: PostgresStore,
    key: Vec<u8>,
}

impl PostgresAuditSink {
    pub(crate) fn new(store: PostgresStore, key: Vec<u8>) -> Self {
        Self { store, key }
    }
}

#[async_trait]
impl AuditSink for PostgresAuditSink {
    async fn record(&self, event: AuditEvent) -> Result<(), KoloError> {
        self.store.append_audit(&event, &self.key).await
    }
}
