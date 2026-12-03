//! Fixed thresholds, output caps and corpus-format constants.
//!
//! These values are part of the harness contract: the gate threshold, the cap
//! on printed failure details, the byte-order mark stripped from a corpus, and
//! the environment variables that select a corpus file. Environment *access*
//! stays in the test files; only the names live here.

/// Minimum number of cases the differential gate requires.
///
/// A smaller corpus fails even when every line passes, so a truncated export
/// can never be mistaken for a passing run.
pub const MIN_CASES: usize = 10_000;

/// Maximum number of failure details kept (and therefore printed) per replay.
/// All failures are still counted in [`crate::ReplaySummary::failed`].
pub const MAX_PRINTED_FAILURES: usize = 20;

/// UTF-8 byte-order mark stripped from the start of a corpus file.
pub const BOM_CHAR: char = '\u{feff}';

/// Environment variable that overrides the differential corpus path.
pub const CORPUS_PATH_ENV: &str = "KOLO_CORPUS_PATH";

/// Environment variable that overrides the golden fixture path.
pub const GOLDEN_PATH_ENV: &str = "KOLO_GOLDEN_PATH";
