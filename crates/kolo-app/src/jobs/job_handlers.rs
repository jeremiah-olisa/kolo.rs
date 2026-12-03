//! Job handler registry built from explicit adapters.

use std::sync::Arc;

use kolo_jobs::{JobHandler, JobKind};
use kolo_service::Ledger;
use kolo_store_postgres::PostgresStore;

use super::audit_handler::AuditJobHandler;
use super::period_handler::PeriodJobHandler;
use super::snapshot_handler::SnapshotJobHandler;
use super::unwired_handler::UnwiredJobHandler;
use super::webhook_handler::WebhookJobHandler;

/// One handler per job kind, wired to the store and the ledger dispatcher.
pub fn job_handlers(store: Arc<PostgresStore>, ledger: Arc<Ledger>) -> Vec<Arc<dyn JobHandler>> {
    let mut handlers: Vec<Arc<dyn JobHandler>> = Vec::new();
    push_snapshot_handlers(&mut handlers, store);
    push_audit_handlers(&mut handlers, ledger.clone());
    push_period_handlers(&mut handlers, ledger);
    handlers.push(Arc::new(WebhookJobHandler));
    push_unwired_handlers(&mut handlers);
    handlers
}

fn push_snapshot_handlers(handlers: &mut Vec<Arc<dyn JobHandler>>, store: Arc<PostgresStore>) {
    for kind in [JobKind::SnapshotRebuild, JobKind::SnapshotVerify] {
        handlers.push(Arc::new(SnapshotJobHandler::new(kind, store.clone())));
    }
}

fn push_audit_handlers(handlers: &mut Vec<Arc<dyn JobHandler>>, ledger: Arc<Ledger>) {
    for kind in [JobKind::IntegrityVerify, JobKind::AuditChainVerify] {
        handlers.push(Arc::new(AuditJobHandler::new(kind, ledger.clone())));
    }
}

fn push_period_handlers(handlers: &mut Vec<Arc<dyn JobHandler>>, ledger: Arc<Ledger>) {
    for kind in [JobKind::PeriodRollover, JobKind::ClosePeriod] {
        handlers.push(Arc::new(PeriodJobHandler::new(kind, ledger.clone())));
    }
}

fn push_unwired_handlers(handlers: &mut Vec<Arc<dyn JobHandler>>) {
    for kind in JobKind::ALL {
        if !matches!(
            kind,
            JobKind::SnapshotRebuild
                | JobKind::SnapshotVerify
                | JobKind::IntegrityVerify
                | JobKind::AuditChainVerify
                | JobKind::PeriodRollover
                | JobKind::ClosePeriod
                | JobKind::OutboundWebhook
        ) {
            handlers.push(Arc::new(UnwiredJobHandler::new(kind)));
        }
    }
}
