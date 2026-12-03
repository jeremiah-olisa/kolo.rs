//! Append-only chain and hash verification.
//!
//! These functions are pure: the caller supplies persisted entries and the
//! verification key. They never repair, rewrite or backfill anything.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::hash::{compute_entry_hash_v3, GENESIS_HASH};
use crate::records::{recompute_entry_balances, JournalEntryV3};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditFailureKind {
    SequenceGap,
    PreviousHashMismatch,
    MissingHash,
    MissingKey,
    HashMismatch,
    UnsupportedVersion,
    BalanceDrift,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditFailure {
    pub sequence_number: i64,
    pub kind: AuditFailureKind,
    pub expected: Option<String>,
    pub actual: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    pub entries_checked: usize,
    pub lines_checked: usize,
    pub failures: Vec<AuditFailure>,
}

impl AuditReport {
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }
}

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
            });
        }
        previous = Some(entry);
    }

    report
}

/// Verify chain links, every stored hash and the before/after balance chain
/// using one key for the whole history.
pub fn verify_integrity(entries: &[JournalEntryV3], key: &[u8]) -> AuditReport {
    verify_integrity_with(entries, |_| Ok(key.to_vec()))
}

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
                        });
                        continue;
                    };
                    if !expected.eq_ignore_ascii_case(stored) {
                        report.failures.push(AuditFailure {
                            sequence_number: entry.sequence_number,
                            kind: AuditFailureKind::HashMismatch,
                            expected: Some(expected),
                            actual: Some(stored.clone()),
                        });
                    }
                }
                Err(error) => report.failures.push(AuditFailure {
                    sequence_number: entry.sequence_number,
                    kind: AuditFailureKind::MissingKey,
                    expected: entry.key_id.clone(),
                    actual: Some(error.to_string()),
                }),
            },
            None => report.failures.push(AuditFailure {
                sequence_number: entry.sequence_number,
                kind: AuditFailureKind::MissingHash,
                expected: None,
                actual: None,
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
                });
            }
        }
        Err(error) => report.failures.push(AuditFailure {
            sequence_number: 0,
            kind: AuditFailureKind::BalanceDrift,
            expected: None,
            actual: Some(error.to_string()),
        }),
    }

    report
}

fn ordered(entries: &[JournalEntryV3]) -> Vec<JournalEntryV3> {
    let mut ordered: Vec<JournalEntryV3> = entries.to_vec();
    ordered.sort_by_key(|entry| entry.sequence_number);
    ordered
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::JournalLineV3;
    use crate::{AccountType, LedgerId, Money, Timestamp};

    fn money(value: &str) -> Money {
        value.parse().unwrap()
    }

    fn line(
        account: &str,
        account_type: AccountType,
        amount: &str,
        debit: bool,
        before: &str,
        after: &str,
    ) -> JournalLineV3 {
        JournalLineV3 {
            id: LedgerId::ZERO,
            account_id: account.parse().unwrap(),
            amount: money(amount),
            is_debit: debit,
            currency: "NGN".into(),
            balance_before: money(before),
            balance_after: money(after),
            description: None,
            created_by_user_id: None,
            metadata_json: None,
            account_type: Some(account_type),
        }
    }

    fn entry(
        sequence: i64,
        previous_hash: &str,
        hash: &str,
        lines: Vec<JournalLineV3>,
    ) -> JournalEntryV3 {
        JournalEntryV3 {
            id: Some(LedgerId::ZERO),
            hash: Some(hash.into()),
            sequence_number: sequence,
            reference: format!("REF-{sequence}"),
            description: "d".into(),
            previous_hash: previous_hash.into(),
            source: "API".into(),
            is_reversal: false,
            signature_version: crate::hash::SIGNATURE_VERSION.into(),
            organisation_id: None,
            book_id: LedgerId::ZERO,
            key_id: None,
            created_by_user_id: "u".into(),
            created_by_user_name: None,
            approved_by_user_id: None,
            approved_at: None,
            reversed_entry_id: None,
            reversal_reason: None,
            correlation_id: None,
            request_ip: None,
            user_agent: None,
            entry_date: Timestamp::UNIX_EPOCH,
            created_at: Timestamp::UNIX_EPOCH,
            lines,
            metadata: None,
        }
    }

    fn correct_chain(key: &[u8]) -> Vec<JournalEntryV3> {
        let cash = "00112233-4455-6677-8899-aabbccddeeff";
        let mut first = entry(
            1,
            GENESIS_HASH,
            "",
            vec![line(cash, AccountType::Asset, "10.00", true, "0", "10.00")],
        );
        first.hash = Some(compute_entry_hash_v3(&first, key));
        let mut second = entry(
            2,
            first.hash.as_deref().unwrap(),
            "",
            vec![line(
                cash,
                AccountType::Asset,
                "5.00",
                true,
                "10.00",
                "15.00",
            )],
        );
        second.hash = Some(compute_entry_hash_v3(&second, key));
        vec![first, second]
    }

    #[test]
    fn a_correct_chain_has_no_failures() {
        let key = b"key";
        let entries = correct_chain(key);
        let chain = verify_chain(&entries);
        assert!(chain.ok(), "{chain:?}");
        let integrity = verify_integrity(&entries, key);
        assert!(integrity.ok(), "{integrity:?}");
        assert_eq!(integrity.entries_checked, 2);
        assert_eq!(integrity.lines_checked, 2);
    }

    #[test]
    fn a_mutated_hash_is_reported_at_its_sequence() {
        let key = b"key";
        let mut entries = correct_chain(key);
        entries[0].hash = Some("f".repeat(64));
        let report = verify_integrity(&entries, key);
        assert!(report
            .failures
            .iter()
            .any(|failure| failure.kind == AuditFailureKind::HashMismatch
                && failure.sequence_number == 1));
        assert!(report.failures.iter().any(|failure| failure.kind
            == AuditFailureKind::PreviousHashMismatch
            && failure.sequence_number == 2));
    }

    #[test]
    fn a_sequence_gap_and_missing_hash_are_reported() {
        let key = b"key";
        let mut entries = correct_chain(key);
        entries[1].sequence_number = 3;
        entries[1].hash = None;
        let report = verify_integrity(&entries, key);
        assert!(report
            .failures
            .iter()
            .any(|f| f.kind == AuditFailureKind::SequenceGap && f.sequence_number == 3));
        assert!(report
            .failures
            .iter()
            .any(|f| f.kind == AuditFailureKind::MissingHash && f.sequence_number == 3));
    }

    #[test]
    fn a_mutated_balance_is_reported_as_drift() {
        let key = b"key";
        let mut entries = correct_chain(key);
        entries[1].lines[0].balance_after = money("99.00");
        entries[1].hash = Some(compute_entry_hash_v3(&entries[1], key));
        let report = verify_integrity(&entries, key);
        assert!(report
            .failures
            .iter()
            .any(|f| f.kind == AuditFailureKind::BalanceDrift && f.sequence_number == 2));
    }

    #[test]
    fn a_key_ring_resolves_rotated_key_ids() {
        let old_key = b"old-key";
        let new_key = b"new-key";
        let cash = "00112233-4455-6677-8899-aabbccddeeff";
        let mut first = entry(
            1,
            GENESIS_HASH,
            "",
            vec![line(cash, AccountType::Asset, "10.00", true, "0", "10.00")],
        );
        first.key_id = Some("old".into());
        first.hash = Some(compute_entry_hash_v3(&first, old_key));
        let mut second = entry(
            2,
            first.hash.as_deref().unwrap(),
            "",
            vec![line(
                cash,
                AccountType::Asset,
                "5.00",
                true,
                "10.00",
                "15.00",
            )],
        );
        second.key_id = Some("new".into());
        second.hash = Some(compute_entry_hash_v3(&second, new_key));

        let report = verify_integrity_with(&[second.clone(), first], |key_id| match key_id {
            Some("old") => Ok(old_key.to_vec()),
            Some("new") => Ok(new_key.to_vec()),
            _ => Err(crate::KoloError::Config("unknown key".into())),
        });
        assert!(report.ok(), "{report:?}");

        let missing = verify_integrity_with(&[second], |_| {
            Err(crate::KoloError::Config("unknown key".into()))
        });
        assert!(missing
            .failures
            .iter()
            .any(|failure| failure.kind == AuditFailureKind::MissingKey));
    }

    #[test]
    fn failures_group_by_sequence() {
        let key = b"key";
        let mut entries = correct_chain(key);
        entries[0].hash = Some("f".repeat(64));
        let report = verify_integrity(&entries, key);
        let grouped = failures_by_sequence(&report);
        assert!(grouped.contains_key(&1));
        assert!(grouped.contains_key(&2));
    }
}
