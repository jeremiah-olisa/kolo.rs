//! Trial-balance report projection for the differential gate.
//!
//! The report is a pure function of the rows the comparator already checks,
//! but the *formatting* (8-decimal strings, ordering, totals, balance sign)
//! is not. This subcommand captures that surface from the Rust service so the
//! C# DTO output can be compared directly.

use serde_json::{json, Value};

use crate::constants::TENANT_ID;
use crate::error::DiffError;
use crate::replay::ledger_factory::{build_ledger, tenant_id};
use crate::store::open_store;

/// The generated script uses 2025 periods.
pub const REPORT_YEAR: i64 = 2025;

pub async fn run(url: &str, out: &str) -> Result<(), DiffError> {
    let store = open_store(url).await?;
    let ledger = build_ledger(&store, tenant_id(TENANT_ID)?)?;
    let mut months = Vec::with_capacity(12);
    for month in 1..=12u32 {
        months.push(month_report(&ledger, month).await?);
    }
    write_json(out, &json!({"year": REPORT_YEAR, "months": months}))
}

async fn month_report(ledger: &kolo_service::Ledger, month: u32) -> Result<Value, DiffError> {
    let response = ledger
        .call(
            "reporting.trial_balance",
            json!({"year": REPORT_YEAR, "month": month}),
        )
        .await
        .map_err(|error| DiffError::message(error.to_string()))?;
    let accounts = response["accounts"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut rows: Vec<Value> = accounts.iter().map(row).collect();
    rows.sort_by(|left, right| left["code"].as_str().cmp(&right["code"].as_str()));
    let total_debits = sum(&rows, "debit")?;
    let total_credits = sum(&rows, "credit")?;
    Ok(json!({
        "year": REPORT_YEAR,
        "month": month,
        "rows": rows,
        "totalDebits": total_debits,
        "totalCredits": total_credits,
        "isBalanced": total_debits == total_credits,
    }))
}

fn row(account: &Value) -> Value {
    json!({
        "code": account["code"],
        "debit": account["debit"],
        "credit": account["credit"],
        "balance": account["balance"],
    })
}

fn sum(rows: &[Value], key: &str) -> Result<String, DiffError> {
    let mut total = kolo_core::Money::parse("0.00000000")
        .map_err(|error| DiffError::message(error.to_string()))?;
    for row in rows {
        let raw = row[key]
            .as_str()
            .ok_or_else(|| DiffError::message(format!("report row is missing {key}")))?;
        let value =
            kolo_core::Money::parse(raw).map_err(|error| DiffError::message(error.to_string()))?;
        total = total
            .checked_add(value)
            .map_err(|error| DiffError::message(error.to_string()))?;
    }
    Ok(total.format_f8())
}

pub(crate) fn write_json(path: &str, value: &Value) -> Result<(), DiffError> {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(path, text)?;
    Ok(())
}
