//! Binary composition root for the axum transport.
//!
//! This is the only place in the server crate that knows about the Postgres
//! provider. The library routes still go through the dispatcher exclusively.

mod audit_sink;
mod constants;
mod env;
mod jobs;
mod keys;
#[cfg(test)]
mod tests;

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use kolo_core::ports::{AuditSink, NoopAuditSink, StaticAuthz};
use kolo_core::{LedgerConfig, LedgerId, Principal};
use kolo_jobs::{oneshot, run_worker, PostgresJobQueue};
use kolo_server::{build_context, router_with_auth, AuthConfig};
use kolo_service::{default_ledger, feature_warnings, Ledger};
use kolo_store_postgres::PostgresStore;
use tokio::net::TcpListener;

use crate::audit_sink::PostgresAuditSink;
use crate::constants::{
    JOB_POLL_INTERVAL_SECS, JOB_WORKER_DISABLED, JOB_WORKER_STARTED, JOB_WORKER_STOPPED,
};
use crate::env::Env;
use crate::jobs::job_handlers;
use crate::keys::load_hash_key;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let env = Env::from_process()?;
    run(env).await
}

/// Wire every adapter together, then serve until the process is stopped.
async fn run(env: Env) -> Result<(), Box<dyn Error>> {
    let config = env.ledger_config();
    config.validate()?;
    let store = PostgresStore::connect(env.database_url.as_str(), env.schema.as_str()).await?;
    let auth = auth_config(&env);
    let ledger = Arc::new(build_ledger(&env, config, store.clone(), auth.clone())?);
    report_feature_warnings(&ledger);

    let (jobs_shutdown, jobs_shutdown_rx) = oneshot::channel();
    start_jobs_worker(&env, store, ledger.clone(), jobs_shutdown_rx).await;

    serve(&env.bind, ledger, auth).await?;
    let _ = jobs_shutdown.send(());
    Ok(())
}

/// Bearer-token verifier. `None` leaves the transport unauthenticated.
fn auth_config(env: &Env) -> Option<Arc<AuthConfig>> {
    env.auth_jwt_secret
        .as_ref()
        .map(|secret| Arc::new(AuthConfig::hs256(secret.as_bytes())))
}

/// Build the ledger with its audit sink, key authority and store ports.
fn build_ledger(
    env: &Env,
    config: LedgerConfig,
    store: PostgresStore,
    auth: Option<Arc<AuthConfig>>,
) -> Result<Ledger, Box<dyn Error>> {
    let principal = Principal::new(LedgerId::ZERO, env.organisation_id)
        .with_permissions(env.permissions.iter().cloned());
    let authz = static_authz(auth.is_some(), &env.permissions);
    let hash_keys = load_hash_key(env)?;
    let (_, audit_key) = hash_keys.resolve(None)?;
    // Access logging is a feature flag. The no-op sink keeps the native and
    // HTTP doors behaviourally identical when it is off (parity profile).
    let audit_sink: Arc<dyn AuditSink> = if env.access_log {
        Arc::new(PostgresAuditSink::new(store.clone(), audit_key))
    } else {
        Arc::new(NoopAuditSink)
    };
    let context = build_context(
        config,
        principal,
        Arc::new(authz),
        audit_sink,
        Arc::new(store.clone()),
        hash_keys,
    )
    .with_reads(Arc::new(store.clone()))
    .with_journal_store(Arc::new(store.clone()))
    .with_audit_store(Arc::new(store.clone()))
    .with_period_store(Arc::new(store));
    Ok(default_ledger(context)?)
}

/// With bearer auth enabled, permissions come from the token claims. A
/// non-empty sentinel makes StaticAuthz consult the principal instead of
/// allowing every caller.
fn static_authz(auth_enabled: bool, permissions: &[String]) -> StaticAuthz {
    if auth_enabled && permissions.is_empty() {
        StaticAuthz::allow(["__token__"])
    } else if permissions.is_empty() {
        StaticAuthz::allow_all()
    } else {
        StaticAuthz::allow(permissions.iter().cloned())
    }
}

fn report_feature_warnings(ledger: &Ledger) {
    for warning in feature_warnings(ledger.context().config.as_ref()) {
        eprintln!("{warning}");
    }
}

/// Start the background job worker unless it is disabled or cannot connect.
async fn start_jobs_worker(
    env: &Env,
    store: PostgresStore,
    ledger: Arc<Ledger>,
    shutdown: oneshot::Receiver<()>,
) {
    if !env.jobs_enabled {
        return;
    }
    match PostgresJobQueue::connect(env.database_url.as_str()).await {
        Ok(queue) => {
            spawn_jobs_worker(queue, store, ledger, shutdown);
            eprintln!("{JOB_WORKER_STARTED}");
        }
        Err(error) => eprintln!("{JOB_WORKER_DISABLED}: {error}"),
    }
}

fn spawn_jobs_worker(
    queue: PostgresJobQueue,
    store: PostgresStore,
    ledger: Arc<Ledger>,
    shutdown: oneshot::Receiver<()>,
) {
    let worker_queue = Arc::new(queue);
    let worker_store = Arc::new(store);
    tokio::spawn(async move {
        if let Err(error) = run_worker(
            worker_queue,
            job_handlers(worker_store, ledger),
            Duration::from_secs(JOB_POLL_INTERVAL_SECS),
            shutdown,
        )
        .await
        {
            eprintln!("{JOB_WORKER_STOPPED}: {error}");
        }
    });
}

async fn serve(
    bind: &str,
    ledger: Arc<Ledger>,
    auth: Option<Arc<AuthConfig>>,
) -> Result<(), Box<dyn Error>> {
    let app = router_with_auth(ledger, auth);
    let listener = TcpListener::bind(bind).await?;
    eprintln!("kolo-server listening on {bind}");
    axum::serve(listener, app).await?;
    Ok(())
}
