//! Compare two captured trial-balance report documents.
//!
//! The drivers emit the same canonical shape, so equality is a direct
//! `serde_json::Value` comparison. The report names the first differing month.

use serde_json::{json, Value};

use crate::error::DiffError;
use crate::reports::write_json;

pub fn run(left: &str, right: &str, out: &str) -> Result<(), DiffError> {
    let left_value = read(left)?;
    let right_value = read(right)?;
    let same = left_value == right_value;
    let report = json!({
        "result": if same { "PASS" } else { "FAIL" },
        "left": left,
        "right": right,
        "firstDivergence": if same {
            Value::Null
        } else {
            first_divergence(&left_value, &right_value)
        },
    });
    write_json(out, &report)?;
    if same {
        Ok(())
    } else {
        Err(DiffError::message(
            "report differential FAIL: see the reports evidence",
        ))
    }
}

fn read(path: &str) -> Result<Value, DiffError> {
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&text)?)
}

fn first_divergence(left: &Value, right: &Value) -> Value {
    let left_months = left["months"].as_array();
    let right_months = right["months"].as_array();
    let Some((left_months, right_months)) = left_months.zip(right_months) else {
        return json!({"kind": "document", "left": left, "right": right});
    };
    for (index, (left_month, right_month)) in left_months.iter().zip(right_months).enumerate() {
        if left_month != right_month {
            return json!({
                "kind": "month",
                "index": index,
                "left": left_month,
                "right": right_month,
            });
        }
    }
    json!({"kind": "length", "left": left_months.len(), "right": right_months.len()})
}
