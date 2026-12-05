use super::*;
use crate::hash::GENESIS_HASH;
use crate::records::JournalEntryV3;

/// Verify sequence continuity and `PreviousHash` links only.
pub fn verify_chain(entries: &[JournalEntryV3]) -> AuditReport {
    let ordered = ordered(entries);
    let mut report = AuditReport {
        entries_checked: ordered.len(),
        ..AuditReport::default()
    };
    let mut expected_sequence = 1i64;
    let mut previous: Option<&JournalEntryV3> = None;

    for entry in &ordered {
        if entry.sequence_number != expected_sequence {
            report.failures.push(AuditFailure {
                sequence_number: entry.sequence_number,
                kind: AuditFailureKind::SequenceGap,
                expected: Some(expected_sequence.to_string()),
                actual: Some(entry.sequence_number.to_string()),
                entry_id: entry.id,
                organisation_id: entry.organisation_id,
            });
        }
        expected_sequence = entry.sequence_number + 1;

        let expected_previous = previous
            .and_then(|prior| prior.hash.as_deref())
            .unwrap_or(GENESIS_HASH);
        if entry.previous_hash != expected_previous {
            report.failures.push(AuditFailure {
                sequence_number: entry.sequence_number,
                kind: AuditFailureKind::PreviousHashMismatch,
                expected: Some(expected_previous.to_owned()),
                actual: Some(entry.previous_hash.clone()),
                entry_id: entry.id,
                organisation_id: entry.organisation_id,
            });
        }
        previous = Some(entry);
    }

    report
}
