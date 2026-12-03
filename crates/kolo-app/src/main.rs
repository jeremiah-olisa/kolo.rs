//! Binary composition root for the axum transport.
//!
//! This is the only place in the server crate that knows about the Postgres
//! provider. The library routes still go through the dispatcher exclusively.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use kolo_core::ports::{NoopAuditSink, StaticAuthz};
use kolo_core::{LedgerConfig, LedgerId, Principal};
use kolo_jobs::{noop_handlers, oneshot, run_worker, PostgresJobQueue};
use kolo_server::{build_context, router};
use kolo_service::{default_ledger, feature_warnings};
use kolo_store_postgres::PostgresStore;
use tokio::net::TcpListener;

const DEFAULT_SCHEMA: &str = "finance";
const DEFAULT_BIND: &str = "127.0.0.1:8080";

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let database_url = required_env("KOLO_DATABASE_URL")?;
    let schema = env_or("KOLO_SCHEMA", DEFAULT_SCHEMA).trim().to_owned();
    let bind = env_or("KOLO_BIND", DEFAULT_BIND).trim().to_owned();
    let multi_tenant = parse_bool_env("KOLO_MULTI_TENANT", false)?;
    let organisation_id = env_or_none("KOLO_ORGANISATION_ID")
        .map(|value| parse_ledger_id(value.trim()))
        .transpose()?;
    let permissions = parse_permissions(std::env::var("KOLO_PERMISSIONS").ok());

    if multi_tenant && organisation_id.is_none() {
        eprintln!(
            "WARN KOLO_MULTI_TENANT=true but KOLO_ORGANISATION_ID is unset; \
             the scaffold principal has no organisation scope"
        );
    }

    let config = LedgerConfig {
        schema: schema.clone(),
        multi_tenant,
        ..LedgerConfig::default()
    };
    config.validate()?;

    let store = PostgresStore::connect(database_url.as_str(), schema.as_str()).await?;
    let principal = Principal::new(LedgerId::ZERO, organisation_id)
        .with_permissions(permissions.iter().cloned());
    let authz = if permissions.is_empty() {
        StaticAuthz::allow_all()
    } else {
        StaticAuthz::allow(permissions.iter().cloned())
    };

    let context = build_context(
        config,
        principal,
        Arc::new(authz),
        Arc::new(NoopAuditSink),
        Arc::new(store.clone()),
    )
    .with_reads(Arc::new(store));
    let ledger = default_ledger(context)?;

    for warning in feature_warnings(ledger.context().config.as_ref()) {
        eprintln!("{warning}");
    }

    let jobs_enabled = parse_bool_env("KOLO_JOBS_ENABLED", true)?;
    let (jobs_shutdown, jobs_shutdown_rx) = oneshot::channel();
    if jobs_enabled {
        match PostgresJobQueue::connect(database_url.as_str()).await {
            Ok(queue) => {
                let worker_queue = Arc::new(queue);
                let worker_shutdown = jobs_shutdown_rx;
                tokio::spawn(async move {
                    if let Err(error) = run_worker(
                        worker_queue,
                        noop_handlers(),
                        Duration::from_secs(2),
                        worker_shutdown,
                    )
                    .await
                    {
                        eprintln!("WARN kolo-jobs worker stopped: {error}");
                    }
                });
                eprintln!("kolo-jobs worker started (poll 2s)");
            }
            Err(error) => {
                eprintln!("WARN kolo-jobs worker disabled: {error}");
            }
        }
    }

    let app = router(Arc::new(ledger));
    let listener = TcpListener::bind(bind.as_str()).await?;
    eprintln!("kolo-server listening on {bind}");

    axum::serve(listener, app).await?;
    let _ = jobs_shutdown.send(());
    Ok(())
}

fn required_env(name: &str) -> Result<String, std::io::Error> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{name} is required"),
        )),
    }
}

fn env_or(name: &str, default: &str) -> String {
    env_or_none(name).unwrap_or_else(|| default.to_owned())
}

fn env_or_none(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn parse_bool_env(name: &str, default: bool) -> Result<bool, std::io::Error> {
    match std::env::var(name) {
        Ok(value) if value.trim().is_empty() => Ok(default),
        Ok(value) => parse_bool(&value).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{name} must be true/false, 1/0, yes/no or on/off; got {value:?}"),
            )
        }),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{name} could not be read: {error}"),
        )),
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_permissions(raw: Option<String>) -> Vec<String> {
    raw.as_deref()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|permission| !permission.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Parse the trusted startup organisation id.
///
/// `LedgerId::FromStr` owns the .NET Guid field layout, so this wrapper only
/// translates the parse error into a startup error. A request body can never
/// set the organisation.
fn parse_ledger_id(raw: &str) -> Result<LedgerId, std::io::Error> {
    raw.parse::<LedgerId>().map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("KOLO_ORGANISATION_ID must be a canonical GUID, got {raw:?}: {error}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_guid_into_ledger_id() {
        let id = parse_ledger_id("00112233-4455-6677-8899-aabbccddeeff")
            .expect("canonical GUID must parse");

        assert_eq!(id.to_string(), "00112233-4455-6677-8899-aabbccddeeff");
    }

    #[test]
    fn rejects_non_guid_organisation_id() {
        assert!(parse_ledger_id("not-a-guid").is_err());
    }

    #[test]
    fn parses_known_boolean_spellings() {
        assert_eq!(parse_bool("true"), Some(true));
        assert_eq!(parse_bool("YES"), Some(true));
        assert_eq!(parse_bool("0"), Some(false));
        assert_eq!(parse_bool("off"), Some(false));
        assert_eq!(parse_bool("maybe"), None);
    }

    #[test]
    fn parses_comma_separated_permissions() {
        let permissions = parse_permissions(Some(
            " finance.account.manage, finance.journal.post ,, ".to_owned(),
        ));

        assert_eq!(
            permissions,
            vec![
                "finance.account.manage".to_owned(),
                "finance.journal.post".to_owned(),
            ]
        );
    }
}
