use super::*;
use std::collections::BTreeMap;

/// Small helper for callers that need to group failures by sequence.
pub fn failures_by_sequence(report: &AuditReport) -> BTreeMap<i64, Vec<&AuditFailure>> {
    let mut grouped: BTreeMap<i64, Vec<&AuditFailure>> = BTreeMap::new();
    for failure in &report.failures {
        grouped
            .entry(failure.sequence_number)
            .or_default()
            .push(failure);
    }
    grouped
}
