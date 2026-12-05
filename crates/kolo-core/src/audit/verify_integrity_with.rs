use super::*;
use crate::hash::compute_entry_hash_v3;
use crate::records::{recompute_entry_balances, JournalEntryV3};

/// Verify with a key ring: each entry is hashed with the key resolved for its
/// stored `KeyId`, so a rotated key does not invalidate old entries.
pub fn verify_integrity_with<F>(entries: &[JournalEntryV3], resolve: F) -> AuditReport
where
    F: Fn(Option<&str>) -> Result<Vec<u8>, crate::KoloError>,
{
    let mut report = verify_chain(entries);
    let ordered = ordered(entries);

    for entry in &ordered {
        match &entry.hash {
            Some(stored) => match resolve(entry.key_id.as_deref()) {
                Ok(key) => {
                    let expected = match entry.signature_version.as_str() {
                        crate::hash::SIGNATURE_VERSION => Some(compute_entry_hash_v3(entry, &key)),
                        crate::hash::SIGNATURE_VERSION_V1 | crate::hash::SIGNATURE_VERSION_V2 => {
                            Some(crate::hash::compute_legacy_entry_hash(entry, &key))
                        }
                        _ => None,
                    };
                    let Some(expected) = expected else {
                        report.failures.push(AuditFailure {
                            sequence_number: entry.sequence_number,
                            kind: AuditFailureKind::UnsupportedVersion,
                            expected: None,
                            actual: Some(entry.signature_version.clone()),
                            entry_id: entry.id,
                            organisation_id: entry.organisation_id,
                        });
                        continue;
                    };
                    if !expected.eq_ignore_ascii_case(stored) {
                        report.failures.push(AuditFailure {
                            sequence_number: entry.sequence_number,
                            kind: AuditFailureKind::HashMismatch,
                            expected: Some(expected),
                            actual: Some(stored.clone()),
                            entry_id: entry.id,
                            organisation_id: entry.organisation_id,
                        });
                    }
                }
                Err(error) => report.failures.push(AuditFailure {
                    sequence_number: entry.sequence_number,
                    kind: AuditFailureKind::MissingKey,
                    expected: entry.key_id.clone(),
                    actual: Some(error.to_string()),
                    entry_id: entry.id,
                    organisation_id: entry.organisation_id,
                }),
            },
            None => report.failures.push(AuditFailure {
                sequence_number: entry.sequence_number,
                kind: AuditFailureKind::MissingHash,
                expected: None,
                actual: None,
                entry_id: entry.id,
                organisation_id: entry.organisation_id,
            }),
        }
    }

    match recompute_entry_balances(&ordered) {
        Ok(balance_report) => {
            report.lines_checked = balance_report.lines_checked;
            for drift in balance_report.drift {
                report.failures.push(AuditFailure {
                    sequence_number: drift.sequence_number,
                    kind: AuditFailureKind::BalanceDrift,
                    expected: Some(drift.computed_after.format_f8()),
                    actual: Some(drift.stored_after.format_f8()),
                    entry_id: None,
                    organisation_id: entries.first().and_then(|entry| entry.organisation_id),
                });
            }
        }
        Err(error) => report.failures.push(AuditFailure {
            sequence_number: 0,
            kind: AuditFailureKind::BalanceDrift,
            expected: None,
            actual: Some(error.to_string()),
            entry_id: None,
            organisation_id: entries.first().and_then(|entry| entry.organisation_id),
        }),
    }

    report
}
