//! Replays the C#-origin 200-row golden fixture.
//!
//! The fixture is produced by `kolo.net/tools/Kolo.Golden` after applying the
//! real C# EF migrations and inserting 200 rows through the real entities and
//! `ComputeHash`.

use std::path::PathBuf;

use kolo_conformance::{load_corpus, replay, verify_case, GOLDEN_PATH_ENV};

const GOLDEN_CASES: usize = 200;

fn golden_path() -> PathBuf {
    if let Some(path) = std::env::var_os(GOLDEN_PATH_ENV) {
        return PathBuf::from(path);
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let preferred = manifest_dir.join("../tests/differential/golden-200.jsonl");
    if preferred.is_file() {
        return preferred;
    }
    manifest_dir.join("../../tests/differential/golden-200.jsonl")
}

#[test]
fn golden_200_replays_at_100_percent() {
    let path = golden_path();
    let displayed = path.display().to_string();
    let summary = replay(&path).unwrap_or_else(|error| panic!("{displayed}: {error}"));
    eprintln!("{summary}");

    assert_eq!(summary.total, GOLDEN_CASES, "golden fixture size changed");
    assert_eq!(summary.failed, 0, "{} golden rows failed", summary.failed);
    assert_eq!(summary.passed, GOLDEN_CASES);
}

#[test]
fn golden_mutation_is_rejected() {
    let path = golden_path();
    let mut cases = load_corpus(&path).expect("load golden");
    let mut case = cases.remove(0);
    case.expected_hash_hex = "0".repeat(64);
    assert!(verify_case(&case).is_err());
}
