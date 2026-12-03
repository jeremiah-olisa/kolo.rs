use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::KoloError;
use serde::Serialize;

use super::command::ExportCsvQuery;
use super::validator::{validate, ValidatedExport};

#[derive(Clone, Debug, Serialize)]
pub struct ExportCsvResponse {
    pub csv: String,
    pub row_count: u64,
    pub neutralised: bool,
}

#[async_trait]
impl Action for ExportCsvQuery {
    type Output = ExportCsvResponse;
    const NAME: &'static str = "reporting.export_csv";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let validated = validate(&self)?;
        let csv = render(&validated);
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(ExportCsvResponse {
            csv,
            row_count: validated.rows.len() as u64,
            neutralised: validated.neutralise,
        })
    }
}

/// RFC 4180 rendering with the C# `ExportService` neutralisation rule.
///
/// Headers are library-owned and only escaped; every cell is neutralised (when
/// enabled) before quoting. The line terminator is `\n`, matching
/// `StringBuilder.AppendLine` on the Linux/macOS hosts the oracle runs on.
pub fn render(validated: &ValidatedExport) -> String {
    let mut out = String::new();
    let headers = validated
        .columns
        .iter()
        .map(|column| escape(column))
        .collect::<Vec<_>>();
    out.push_str(&headers.join(","));
    out.push('\n');

    for row in &validated.rows {
        let cells = row
            .iter()
            .map(|cell| {
                let value = if validated.neutralise {
                    neutralise_formula(cell)
                } else {
                    cell.clone()
                };
                escape(&value)
            })
            .collect::<Vec<_>>();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

/// A leading `=`, `+`, `-`, `@`, tab or carriage return would be interpreted as
/// a formula (or stripped into one) by spreadsheet importers, so it is prefixed
/// with an apostrophe that renders the cell as literal text. The `-` prefix
/// also blocks negative numbers: that is the documented C# trade-off.
fn neutralise_formula(value: &str) -> String {
    match value.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{value}"),
        _ => value.to_owned(),
    }
}

fn escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}
