//! Tally of one full corpus replay.

use std::fmt;

/// Result of replaying an entire corpus.
///
/// `failed` counts every mismatch; `failures` holds at most
/// [`MAX_PRINTED_FAILURES`](crate::MAX_PRINTED_FAILURES) detailed messages to
/// keep output bounded.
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
