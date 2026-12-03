//! Replays the real C# oracle corpus through `kolo-core::hash`.
//!
//! `KOLO_CORPUS_PATH` selects the corpus (absolute path recommended; relative
//! paths resolve against the test binary's working directory, the crate root).
//! Otherwise the corpus is discovered relative to this crate's manifest.
//!
//! Two tests run: the full 10,000-case gate at 100.000%, and a negative
//! meta-test proving that a mutated oracle hash is actually rejected.

use std::path::PathBuf;

use kolo_conformance::{load_corpus, replay, verify_case, ReplaySummary};

const MIN_CASES: usize = 10_000;

fn corpus_path() -> PathBuf {
    if let Some(path) = std::env::var_os("KOLO_CORPUS_PATH") {
        return PathBuf::from(path);
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let preferred = manifest_dir.join("../tests/differential/corpus.jsonl");
    if preferred.is_file() {
        return preferred;
    }

    // Current workspace layout keeps the differential corpus at the root.
    manifest_dir.join("../../tests/differential/corpus.jsonl")
}

fn replay_gate() -> ReplaySummary {
    let path = corpus_path();
    let panic_path = path.display().to_string();
    let summary = replay(&path).unwrap_or_else(|error| panic!("{panic_path}: {error}"));
    eprintln!("{summary}");

    assert!(
        summary.total >= MIN_CASES,
        "corpus {} has only {} cases; the gate requires at least {MIN_CASES}",
        panic_path,
        summary.total
    );
    assert_eq!(
        summary.failed, 0,
        "{} of {} cases failed the C# oracle comparison",
        summary.failed, summary.total
    );
    assert_eq!(summary.passed, summary.total, "not every case passed");

    summary
}

#[test]
fn full_corpus_replays_at_100_percent() {
    let summary = replay_gate();
    eprintln!(
        "corpus gate: {}/{} = {:.3}%",
        summary.passed,
        summary.total,
        100.0 * summary.passed as f64 / summary.total as f64
    );
}

#[test]
fn mutated_expected_hash_is_rejected() {
    let path = corpus_path();
    let panic_path = path.display().to_string();
    let mut cases = load_corpus(&path).unwrap_or_else(|error| panic!("{panic_path}: {error}"));
    assert!(!cases.is_empty(), "corpus {panic_path} has no cases");

    let mut case = cases.remove(0);
    let last = case
        .expected_hash_hex
        .pop()
        .expect("expected hash is empty");
    case.expected_hash_hex
        .push(if last == '0' { '1' } else { '0' });

    let error = verify_case(&case).expect_err("mutated oracle hash must fail");
    assert!(error.contains(case.name.as_str()), "{error}");
    assert!(error.contains("v3 hash mismatch"), "{error}");
    assert!(error.contains(case.expected_hash_hex.as_str()), "{error}");
    assert!(error.contains("expected:"), "{error}");
    assert!(error.contains("actual:"), "{error}");
    assert!(error.contains("preimage:"), "{error}");
}
