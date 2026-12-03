use super::command::ExportCsvQuery;
use super::handler::render;
use super::validator::{validate, ValidatedExport};
use kolo_core::action::Action;

#[test]
fn action_name_is_stable() {
    assert_eq!(ExportCsvQuery::NAME, "reporting.export_csv");
}

fn export(cells: &[&str], neutralise: bool) -> String {
    render(&ValidatedExport {
        columns: vec!["Value".to_owned()],
        rows: cells.iter().map(|cell| vec![(*cell).to_owned()]).collect(),
        neutralise,
    })
}

fn data_line(csv: &str) -> String {
    csv.split('\n')
        .nth(1)
        .expect("a data line")
        .trim_end_matches('\r')
        .to_owned()
}

#[test]
fn formula_prefixes_are_neutralised() {
    assert_eq!(
        data_line(&export(&["=cmd|' /C calc'!A0"], true)),
        "'=cmd|' /C calc'!A0"
    );
    assert_eq!(data_line(&export(&["+1"], true)), "'+1");
    assert_eq!(data_line(&export(&["-1"], true)), "'-1");
    assert_eq!(data_line(&export(&["@SUM(A1)"], true)), "'@SUM(A1)");
    assert_eq!(data_line(&export(&["\tTabbed"], true)), "'\tTabbed");
    assert_eq!(data_line(&export(&["\rCR"], true)), "\"'\rCR\"");
}

#[test]
fn ordinary_text_keeps_rfc_quoting() {
    assert!(export(&["ordinary text"], true).ends_with("ordinary text\n"));
    assert!(export(&["a,b"], true).ends_with("\"a,b\"\n"));
    assert!(export(&["say \"hi\""], true).ends_with("\"say \"\"hi\"\"\"\n"));
    assert!(export(&["line1\nline2"], true).contains("\"line1\nline2\""));
}

#[test]
fn neutralisation_can_be_disabled_and_headers_are_never_neutralised() {
    assert_eq!(data_line(&export(&["=cmd"], false)), "=cmd");
    let csv = render(&ValidatedExport {
        columns: vec!["=Header".to_owned()],
        rows: Vec::new(),
        neutralise: true,
    });
    assert_eq!(csv, "=Header\n");
}

#[test]
fn empty_cells_stay_empty_and_rows_are_newline_terminated() {
    assert_eq!(export(&["", "a"], true), "Value\n\na\n");
}

#[test]
fn validation_rejects_ragged_rows_and_empty_columns() {
    let empty = ExportCsvQuery {
        columns: Vec::new(),
        rows: Vec::new(),
        neutralise: true,
    };
    assert!(validate(&empty).is_err());

    let ragged = ExportCsvQuery {
        columns: vec!["A".to_owned(), "B".to_owned()],
        rows: vec![vec!["only-one".to_owned()]],
        neutralise: true,
    };
    let error = validate(&ragged).expect_err("ragged row");
    assert!(error.to_string().contains("row 0"));
}
