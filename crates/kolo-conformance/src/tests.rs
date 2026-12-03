//! Unit tests for corpus loading, empty-corpus rejection and summary output.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{load_corpus, ReplaySummary, BOM_CHAR};

fn temp_corpus(name: &str, body: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "kolo-conformance-{name}-{}-{unique}.jsonl",
        std::process::id()
    ));
    fs::write(&path, body.as_bytes()).expect("write temporary corpus");
    path
}

#[test]
fn load_corpus_reports_physical_line_numbers_and_ignores_blanks() {
    // Blank lines precede the malformed one: the reported number must be
    // the physical line in the file, not the count of non-blank lines.
    let path = temp_corpus("bad-line", &format!("{BOM_CHAR}\n\nnot json\n"));

    let error = load_corpus(&path).expect_err("malformed line must fail");
    fs::remove_file(&path).ok();

    assert!(error.contains("line 3"), "{error}");
}

#[test]
fn empty_corpus_is_not_a_pass() {
    let path = temp_corpus("empty", "\n\n  \n");

    let error = load_corpus(&path).expect_err("empty corpus must fail");
    fs::remove_file(&path).ok();

    assert!(error.contains("contains no cases"), "{error}");
}

#[test]
fn summary_display_reports_three_decimal_percent() {
    let summary = ReplaySummary {
        total: 10_000,
        passed: 10_000,
        failed: 0,
        failures: Vec::new(),
    };
    assert!(summary.to_string().contains("100.000%"), "{summary}");
}
