//! Replays the committed sample corpus, and any corpus selected by
//! `KOLO_CORPUS_PATH`, against the Rust hash implementation.
//!
//! The external-corpus test deliberately skips when the variable is absent so
//! ordinary `cargo test` stays hermetic. It never invents cases and never
//! rewrites the corpus.

use std::path::{Path, PathBuf};

#[test]
fn committed_sample_corpus_verifies() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/differential/corpus.sample.jsonl");
    replay(&path);
}

#[test]
fn replays_external_corpus_when_kolo_corpus_path_is_set() {
    let Ok(path) = std::env::var("KOLO_CORPUS_PATH") else {
        return;
    };
    replay(Path::new(&path));
}

fn replay(path: &Path) {
    let cases = kolo_conformance::load_corpus(path).unwrap_or_else(|error| panic!("{error}"));
    let mut failures = Vec::new();

    for case in &cases {
        if let Err(error) = kolo_conformance::verify_case(case) {
            failures.push(error);
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} cases failed:\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );

    eprintln!("replayed {} cases from {}", cases.len(), path.display());
}
