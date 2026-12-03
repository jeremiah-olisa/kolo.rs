//! Real differential conformance harness for the C# v3 hash oracle.
//!
//! Every [`CorpusCase`] is one line of the append-only corpus exported by
//! `Kolo.Ledger`: the exact `JournalEntryV3` fields, the HMAC key bytes and the
//! **oracle's** expected hash. This crate replays those cases through
//! [`kolo_core::hash`] and reports the result.
//!
//! This is evidence, **not** a second implementation of the hash chain. No
//! preimage, HMAC or hex logic lives here; all of it belongs to
//! `kolo_core::hash`. A passing run is a claim only about the cases in the
//! corpus: the gate is at least 10,000 cases at 100.000% (zero failures).

use std::fmt;
use std::fs;
use std::path::Path;

use kolo_core::hash::{build_v3_preimage, compute_entry_hash_v3, JournalEntryV3};
use serde::Deserialize;

/// Maximum number of failure details kept (and therefore printed) per replay.
/// All failures are still counted in [`ReplaySummary::failed`].
const MAX_PRINTED_FAILURES: usize = 20;

/// One line of the append-only C# oracle corpus.
///
/// `key_hex` is hex encoded so the corpus stays valid JSON; `entry` deserializes
/// directly into the core protocol type, so no transport shim can drift from
/// the real preimage.
#[derive(Clone, Debug, Deserialize)]
pub struct CorpusCase {
    pub name: String,
    pub key_hex: String,
    pub expected_hash_hex: String,
    pub entry: JournalEntryV3,
}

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

/// Load a JSON Lines corpus exported by the C# oracle.
///
/// Blank lines are ignored so an append-only export can keep readable spacing.
/// A corpus with no cases is rejected: an empty corpus must never be mistaken
/// for a passing run. Parse errors include the 1-based physical line number.
pub fn load_corpus(path: &Path) -> Result<Vec<CorpusCase>, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("failed to read corpus {}: {error}", path.display()))?;
    let text = contents.strip_prefix('\u{feff}').unwrap_or(&contents);

    let mut cases = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }

        let case = serde_json::from_str::<CorpusCase>(line).map_err(|error| {
            format!(
                "invalid corpus JSON in {} at line {}: {error}",
                path.display(),
                index + 1
            )
        })?;
        cases.push(case);
    }

    if cases.is_empty() {
        return Err(format!(
            "corpus {} contains no cases; refusing to treat it as a pass",
            path.display()
        ));
    }

    Ok(cases)
}

/// Result of replaying an entire corpus.
///
/// `failed` counts every mismatch; `failures` holds at most
/// [`MAX_PRINTED_FAILURES`] detailed messages to keep output bounded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplaySummary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub failures: Vec<String>,
}

impl fmt::Display for ReplaySummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let percent = if self.total == 0 {
            0.0
        } else {
            100.0 * self.passed as f64 / self.total as f64
        };
        write!(
            f,
            "replay: {} cases, {} passed, {} failed ({percent:.3}%)",
            self.total, self.passed, self.failed
        )?;
        if self.failed > self.failures.len() {
            write!(
                f,
                "; showing {} of {} failure details",
                self.failures.len(),
                self.failed
            )?;
        }
        Ok(())
    }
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

fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
    if input.is_empty() {
        return Err("key_hex is empty".to_owned());
    }

    if !input.len().is_multiple_of(2) {
        return Err(format!(
            "key_hex must contain an even number of hex characters (got {})",
            input.len()
        ));
    }

    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len() / 2);
    for (index, pair) in bytes.chunks(2).enumerate() {
        let offset = index * 2;
        let high = hex_nibble(pair[0]).ok_or_else(|| invalid_hex(offset, pair[0]))?;
        let low = hex_nibble(pair[1]).ok_or_else(|| invalid_hex(offset + 1, pair[1]))?;
        decoded.push((high << 4) | low);
    }

    Ok(decoded)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn invalid_hex(offset: usize, byte: u8) -> String {
    format!("key_hex has a non-hex byte 0x{byte:02x} at offset {offset}; expected 0-9, a-f or A-F")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_corpus(name: &str, body: &str) -> std::path::PathBuf {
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
        let path = temp_corpus("bad-line", "\u{feff}\n\nnot json\n");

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
}
