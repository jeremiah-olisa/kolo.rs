//! Run the real Rust `audit.verify_integrity` action against a database.

use serde_json::{json, Value};

use crate::constants::SCHEMA;
use crate::error::DiffError;
use crate::replay::ledger_factory::build_ledger;
use crate::store::open_store;

pub async fn probe(url: &str, tenant: &str) -> Result<Value, DiffError> {
    let store = open_store(url).await?;
    let ledger = build_ledger(&store, crate::replay::ledger_factory::tenant_id(tenant)?)?;
    let report = ledger
        .call("audit.verify_integrity", json!({}))
        .await
        .map_err(|error| DiffError::Database(format!("{SCHEMA}: {error}")))?;
    let failures = report
        .get("failures")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    Ok(json!({
        "ok": failures == 0,
        "entriesChecked": report.get("entries_checked").cloned().unwrap_or(Value::Null),
        "linesChecked": report.get("lines_checked").cloned().unwrap_or(Value::Null),
        "failures": failures,
    }))
}
