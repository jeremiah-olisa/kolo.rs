//! Compose the real ledger context used by replay and the audit probe.

use std::sync::Arc;

use kolo_core::ports::{NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{LedgerConfig, LedgerId, Principal};
use kolo_server::build_context;
use kolo_service::{default_ledger, Ledger};
use kolo_store_postgres::PostgresStore;

use crate::constants::{ACTOR_ID, ACTOR_PERMISSIONS, HMAC_KEY};
use crate::error::DiffError;

pub fn actor_id() -> Result<LedgerId, DiffError> {
    LedgerId::parse_dotnet_str(ACTOR_ID).map_err(|error| DiffError::message(error.to_string()))
}

pub fn tenant_id(raw: &str) -> Result<LedgerId, DiffError> {
    LedgerId::parse_dotnet_str(raw).map_err(|error| DiffError::message(error.to_string()))
}

pub fn build_ledger(store: &PostgresStore, tenant: LedgerId) -> Result<Ledger, DiffError> {
    let config = LedgerConfig {
        multi_tenant: true,
        ..LedgerConfig::default()
    };
    let principal = Principal::new(actor_id()?, Some(tenant))
        .with_permissions(ACTOR_PERMISSIONS.iter().copied());
    let hash_keys = Arc::new(StaticHashKeyProvider::new(None, HMAC_KEY.to_vec()));
    let context = build_context(
        config,
        principal,
        Arc::new(StaticAuthz::allow_all()),
        Arc::new(NoopAuditSink),
        Arc::new(store.clone()),
        hash_keys,
    )
    .with_reads(Arc::new(store.clone()))
    .with_journal_store(Arc::new(store.clone()))
    .with_audit_store(Arc::new(store.clone()))
    .with_period_store(Arc::new(store.clone()));
    Ok(default_ledger(context)?)
}
