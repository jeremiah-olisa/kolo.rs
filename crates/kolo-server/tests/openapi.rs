//! OpenAPI contract tests (`T-OPENAPI-001`, `T-OPENAPI-002`).

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use kolo_core::ports::{NoopAuditSink, StaticAuthz, StaticHashKeyProvider};
use kolo_core::{LedgerConfig, LedgerId, Principal};
use kolo_server::build_context;
use kolo_server::openapi::document;
use kolo_service::{default_ledger, Ledger};
use serde_json::Value;
use support::TestStore;

fn test_ledger() -> Ledger {
    let context = build_context(
        LedgerConfig::default(),
        Principal::new(LedgerId::ZERO, Some(LedgerId::ZERO)),
        Arc::new(StaticAuthz::allow_all()),
        Arc::new(NoopAuditSink),
        Arc::new(TestStore),
        Arc::new(StaticHashKeyProvider::dev()),
    );
    default_ledger(context).expect("default ledger must build")
}

fn generated() -> (Vec<&'static str>, Value) {
    let ledger = test_ledger();
    let operations = ledger.operations();
    let document = document(&operations);
    (operations, document)
}

#[test]
fn t_openapi_001_document_is_valid_and_covers_the_registry() {
    let (operations, document) = generated();
    let text = serde_json::to_string(&document).expect("document must serialize");
    let parsed: Value = serde_json::from_str(&text).expect("document must be valid JSON");

    assert_eq!(parsed["openapi"], "3.1.0");
    assert!(parsed["paths"]["/health"].is_object(), "missing /health");

    let paths = parsed["paths"]
        .as_object()
        .expect("paths must be an object");
    let ops_paths = paths
        .keys()
        .filter(|path| path.starts_with("/ops/"))
        .count();
    assert_eq!(ops_paths, 28);
    assert_eq!(ops_paths, operations.len());
}

#[test]
fn t_openapi_002_committed_document_matches_generator() {
    let (_, document) = generated();
    let rendered = format!(
        "{}\n",
        serde_json::to_string_pretty(&document).expect("document must serialize")
    );
    let path = repo_root().join("openapi.json");

    if std::env::var("KOLO_UPDATE_OPENAPI").as_deref() == Ok("1") {
        std::fs::write(&path, &rendered).expect("write openapi.json");
        return;
    }

    let committed = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    assert_eq!(
        committed, rendered,
        "openapi.json is stale; regenerate with \
         KOLO_UPDATE_OPENAPI=1 cargo test -p kolo-server --test openapi"
    );
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}
