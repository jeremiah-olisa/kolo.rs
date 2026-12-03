//! Single-case verification and whole-corpus replay.

use std::path::Path;

use kolo_core::hash::{build_v3_preimage, compute_entry_hash_v3};

use crate::constants::MAX_PRINTED_FAILURES;
use crate::corpus::{decode_hex, load_corpus};
use crate::corpus_case::CorpusCase;
use crate::replay_summary::ReplaySummary;

/// Verify one oracle case against the Rust implementation in
/// [`kolo_core::hash`].
///
/// Hex casing is not part of the protocol, so expected and actual are compared
/// case-insensitively. A mismatch reports the case name, both hashes and the
/// exact preimage that was hashed, so a failure is diagnosable without reruns.
pub fn verify_case(case: &CorpusCase) -> Result<(), String> {
    let key = decode_hex(&case.key_hex)
        .map_err(|error| format!("case {:?}: invalid key_hex: {error}", case.name))?;

    let preimage = build_v3_preimage(&case.entry);
    let actual_hash_hex = compute_entry_hash_v3(&case.entry, &key);

    if actual_hash_hex.eq_ignore_ascii_case(&case.expected_hash_hex) {
        return Ok(());
    }

    Err(format!(
        "case {:?}: v3 hash mismatch\n  expected: {}\n  actual:   {}\n  preimage:\n{}",
        case.name, case.expected_hash_hex, actual_hash_hex, preimage
    ))
}

/// Load and replay `path`, counting all cases and printing at most 20 failure
/// details. A single mismatch is a finding, never something to repair here.
pub fn replay(path: &Path) -> Result<ReplaySummary, String> {
    let cases = load_corpus(path)?;
    let mut summary = ReplaySummary {
        total: cases.len(),
        ..ReplaySummary::default()
    };

    for case in &cases {
        match verify_case(case) {
            Ok(()) => summary.passed += 1,
            Err(error) => {
                summary.failed += 1;
                if summary.failures.len() < MAX_PRINTED_FAILURES {
                    summary.failures.push(error);
                }
            }
        }
    }

    for failure in &summary.failures {
        eprintln!("{failure}");
    }

    Ok(summary)
}
