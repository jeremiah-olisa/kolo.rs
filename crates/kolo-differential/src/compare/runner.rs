//! `compare` subcommand: canonical projections, audit probes, report writing.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::compare::audit_probe::probe;
use crate::compare::projection::{audit_count, project_all};
use crate::compare::summary::render;
use crate::constants::{AUDIT_TABLE, TENANT_ID};
use crate::error::DiffError;
use crate::store::open_store;

pub struct CompareInput {
    pub left: String,
    pub right: String,
    pub out: String,
    pub summary: String,
    pub ops: Option<usize>,
    pub seed: Option<u64>,
    pub left_ms: Option<u64>,
    pub right_ms: Option<u64>,
}

pub async fn run(input: CompareInput) -> Result<(), DiffError> {
    let started = std::time::Instant::now();
    let left = open_store(&input.left).await?;
    let right = open_store(&input.right).await?;
    let left_audit = probe(&input.left, TENANT_ID).await?;
    let right_audit = probe(&input.right, TENANT_ID).await?;
    let left_tables = project_all(left.pool(), TENANT_ID).await?;
    let right_tables = project_all(right.pool(), TENANT_ID).await?;
    let (tables, tables_match) = compare_tables(&left_tables, &right_tables);
    let audit_counts = json!({
        "left": audit_count(left.pool(), TENANT_ID).await?,
        "right": audit_count(right.pool(), TENANT_ID).await?,
    });
    let passed = tables_match && audit_value_ok(&left_audit) && audit_value_ok(&right_audit);
    let result = if passed { "PASS" } else { "FAIL" };
    let report = build_report(
        &input,
        result,
        started.elapsed().as_millis() as u64,
        tables,
        left_audit,
        right_audit,
        audit_counts,
    );
    write_report(&input.out, &report)?;
    write_summary(&input.summary, &report)?;
    print_report(&report);
    if passed {
        Ok(())
    } else {
        Err(DiffError::message(
            "differential FAIL: see the report for the first divergence",
        ))
    }
}

fn compare_tables(
    left: &BTreeMap<&'static str, Vec<Value>>,
    right: &BTreeMap<&'static str, Vec<Value>>,
) -> (BTreeMap<String, Value>, bool) {
    let mut tables = BTreeMap::new();
    let mut matched = true;
    for (name, left_rows) in left {
        let right_rows = right.get(name).cloned().unwrap_or_default();
        let first = divergence(left_rows, &right_rows);
        let same = first.is_null();
        matched &= same;
        tables.insert(
            (*name).to_owned(),
            json!({
                "leftRows": left_rows.len(),
                "rightRows": right_rows.len(),
                "match": same,
                "firstDivergence": first,
            }),
        );
    }
    (tables, matched)
}

fn divergence(left: &[Value], right: &[Value]) -> Value {
    let length = left.len().max(right.len());
    for index in 0..length {
        let left_row = left.get(index).unwrap_or(&Value::Null);
        let right_row = right.get(index).unwrap_or(&Value::Null);
        if left_row != right_row {
            return json!({"index": index, "left": left_row, "right": right_row});
        }
    }
    Value::Null
}

fn build_report(
    input: &CompareInput,
    result: &str,
    compare_ms: u64,
    mut tables: BTreeMap<String, Value>,
    left_audit: Value,
    right_audit: Value,
    audit_counts: Value,
) -> Value {
    tables.insert(
        AUDIT_TABLE.to_owned(),
        json!({
            "leftRows": audit_counts["left"],
            "rightRows": audit_counts["right"],
            "compared": false,
            "note": "Excluded from equality: both harness drivers use a no-op access logger and audit row coverage legitimately differs. Counts are informational only.",
        }),
    );
    json!({
        "generatedAt": now(),
        "result": result,
        "tenant": TENANT_ID,
        "ops": input.ops,
        "seed": input.seed,
        "timings": {
            "rustMs": input.left_ms,
            "csharpMs": input.right_ms,
            "compareMs": compare_ms,
        },
        "tables": tables,
        "audit": {"left": left_audit, "right": right_audit},
        "notes": notes(),
    })
}

fn audit_value_ok(value: &Value) -> bool {
    value["ok"].as_bool().unwrap_or(false)
}

fn notes() -> Vec<&'static str> {
    vec![
        "Ids, CreatedAt, UpdatedAt, EntryHash, PreviousHash and report generatedAt are not compared.",
        "Journal reversal entryDate is a wall-clock timestamp on both sides; it is replaced by the sentinel REVERSAL_TIMESTAMP.",
        "Period end is compared as the calendar last day: C# stores the final microsecond, Rust stores the exclusive next-month boundary. Both describe the same month window.",
        "FinanceAuditEntries is not compared row-by-row; audit integrity is proven by running the real audit.verify_integrity action on both databases.",
        "Both harness drivers use a no-op access logger for this run, so FinanceAuditEntries counts are informational and expected to be zero on both sides.",
    ]
}

fn write_report(path: &str, report: &Value) -> Result<(), DiffError> {
    create_parent(path)?;
    let mut text = serde_json::to_string_pretty(report)?;
    text.push('\n');
    std::fs::write(path, text)?;
    Ok(())
}

fn write_summary(path: &str, report: &Value) -> Result<(), DiffError> {
    create_parent(path)?;
    std::fs::write(path, render(report))?;
    Ok(())
}

fn create_parent(path: &str) -> Result<(), DiffError> {
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

fn print_report(report: &Value) {
    println!("result: {}", report["result"].as_str().unwrap_or("FAIL"));
    if let Some(tables) = report["tables"].as_object() {
        for (name, table) in tables {
            let compared = table["compared"].as_bool().unwrap_or(true);
            let verdict = if !compared {
                "excluded"
            } else if table["match"].as_bool().unwrap_or(false) {
                "match"
            } else {
                "MISMATCH"
            };
            println!(
                "  {name}: left={} right={} {verdict}",
                table["leftRows"], table["rightRows"]
            );
        }
    }
    println!("  audit rust: {}", report["audit"]["left"]);
    println!("  audit csharp: {}", report["audit"]["right"]);
}

fn now() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as i128)
        .unwrap_or(0);
    kolo_core::Timestamp::from_unix_nanos(nanos).format_dotnet_o()
}
