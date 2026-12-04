//! Human-readable summary rendered next to the JSON report.

use serde_json::Value;

pub fn render(report: &Value) -> String {
    let mut out = String::new();
    out.push_str("# Differential replay report\n\n");
    out.push_str(&format!("**Result:** {}\n\n", field(report, "result")));
    out.push_str(&format!("- Tenant: `{}`\n", field(report, "tenant")));
    out.push_str(&format!("- Generated: {}\n", field(report, "generatedAt")));
    out.push_str(&format!(
        "- Operations: {} (seed {})\n\n",
        report
            .get("ops")
            .map(Value::to_string)
            .unwrap_or_else(|| "n/a".to_owned()),
        report
            .get("seed")
            .map(Value::to_string)
            .unwrap_or_else(|| "n/a".to_owned())
    ));
    out.push_str("## Timings\n\n");
    let timings = report.get("timings").cloned().unwrap_or(Value::Null);
    out.push_str(&format!(
        "- Rust replay: {} ms\n- C# replay: {} ms\n- Compare: {} ms\n\n",
        number(&timings, "rustMs"),
        number(&timings, "csharpMs"),
        number(&timings, "compareMs")
    ));
    out.push_str("## Tables compared\n\n");
    out.push_str("| Table | Rust rows | C# rows | Match |\n|---|---:|---:|:---:|\n");
    if let Some(tables) = report.get("tables").and_then(Value::as_object) {
        for (name, table) in tables {
            out.push_str(&row(name, table));
        }
    }
    out.push_str("\n## Audit integrity\n\n");
    let audit = report.get("audit").cloned().unwrap_or(Value::Null);
    out.push_str(&audit_line("Rust", audit.get("left")));
    out.push_str(&audit_line("C#", audit.get("right")));
    out.push_str("\n## Notes\n\n");
    if let Some(notes) = report.get("notes").and_then(Value::as_array) {
        for note in notes {
            out.push_str(&format!("- {}\n", note.as_str().unwrap_or_default()));
        }
    }
    out
}

fn row(name: &str, table: &Value) -> String {
    let compared = table
        .get("compared")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let verdict = if !compared {
        "n/a"
    } else if table.get("match").and_then(Value::as_bool).unwrap_or(false) {
        "yes"
    } else {
        "**no**"
    };
    format!(
        "| {name} | {} | {} | {verdict} |\n",
        number(table, "leftRows"),
        number(table, "rightRows")
    )
}

fn audit_line(label: &str, value: Option<&Value>) -> String {
    let Some(value) = value else {
        return format!("- {label}: not run\n");
    };
    format!(
        "- {label}: ok={}, entries={}, lines={}, failures={}\n",
        value.get("ok").and_then(Value::as_bool).unwrap_or(false),
        number(value, "entriesChecked"),
        number(value, "linesChecked"),
        number(value, "failures")
    )
}

fn field(report: &Value, key: &str) -> String {
    report
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("n/a")
        .to_owned()
}

fn number(value: &Value, key: &str) -> String {
    value
        .get(key)
        .map(Value::to_string)
        .unwrap_or_else(|| "n/a".to_owned())
}
