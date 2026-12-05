use crate::hash::{compute_entry_hash_v3, GENESIS_HASH};
use crate::records::JournalEntryV3;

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

fn tenant(value: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(value).expect("valid tenant id")
}

/// A correct chain for one organisation, with deterministic per-entry ids.
fn band_chain(organisation: Option<LedgerId>, key: &[u8], length: i64) -> Vec<JournalEntryV3> {
    let cash = "00112233-4455-6677-8899-aabbccddeeff";
    let mut previous = GENESIS_HASH.to_owned();
    let mut entries = Vec::new();
    for sequence in 1..=length {
        let before = format!("{}.00", sequence - 1);
        let after = format!("{sequence}.00");
        let mut entry = entry(
            sequence,
            &previous,
            "",
            vec![line(
                cash,
                AccountType::Asset,
                "1.00",
                true,
                &before,
                &after,
            )],
        );
        entry.organisation_id = organisation;
        entry.id = Some(
            LedgerId::parse_dotnet_str(&format!("01920000-0000-7000-8000-{sequence:012x}"))
                .expect("entry id"),
        );
        entry.hash = Some(compute_entry_hash_v3(&entry, key));
        previous = entry.hash.clone().expect("hash");
        entries.push(entry);
    }
    entries
}

#[test]
fn two_tenant_bands_verify_independently() {
    let key = b"key";
    let tenant_a = tenant("01920000-0000-7000-8000-00000000a001");
    let tenant_b = tenant("01920000-0000-7000-8000-00000000b002");
    let mut band_a = band_chain(Some(tenant_a), key, 2);
    let band_b = band_chain(Some(tenant_b), key, 1);
    let tampered_id = band_a[1].id;

    // Break tenant A's link without touching tenant B.
    band_a[1].previous_hash = "deadbeef".into();

    let report = verify_chain_bands(&[
        AuditBand {
            organisation_id: Some(tenant_a),
            entries: band_a,
        },
        AuditBand {
            organisation_id: Some(tenant_b),
            entries: band_b,
        },
    ]);

    assert_eq!(report.bands.len(), 2);
    assert_eq!(report.entries_checked, 3);
    assert!(!report.bands[0].valid, "tenant A is tampered");
    assert!(report.bands[1].valid, "tenant B is unaffected");
    assert_eq!(report.bands[0].entries, 2);
    assert_eq!(report.bands[0].first_sequence, 1);
    assert_eq!(report.bands[0].last_sequence, 2);
    assert_eq!(report.bands[1].first_sequence, 1);
    assert_eq!(report.bands[1].last_sequence, 1);
    assert!(report.failures.iter().any(|failure| failure.kind
        == AuditFailureKind::PreviousHashMismatch
        && failure.entry_id == tampered_id
        && failure.organisation_id == Some(tenant_a)));
    assert!(!report
        .failures
        .iter()
        .any(|failure| failure.organisation_id == Some(tenant_b)));
}

#[test]
fn legacy_null_band_is_included() {
    let key = b"key";
    let tenant_b = tenant("01920000-0000-7000-8000-00000000b002");
    let report = verify_chain_bands(&[
        AuditBand {
            organisation_id: None,
            entries: band_chain(None, key, 2),
        },
        AuditBand {
            organisation_id: Some(tenant_b),
            entries: band_chain(Some(tenant_b), key, 1),
        },
    ]);

    assert!(report.ok(), "{report:?}");
    assert_eq!(report.bands.len(), 2);
    assert_eq!(report.entries_checked, 3);
    assert!(report
        .bands
        .iter()
        .any(|band| band.organisation_id.is_none()));
}

#[test]
fn entry_id_is_present_on_a_chain_failure() {
    let key = b"key";
    let entries = band_chain(None, key, 2);
    let expected_id = entries[1].id;
    let mut tampered = entries;
    tampered[1].previous_hash = "deadbeef".into();

    let report = verify_chain(&tampered);
    let failure = report
        .failures
        .iter()
        .find(|failure| failure.kind == AuditFailureKind::PreviousHashMismatch)
        .expect("previous-hash failure");
    assert_eq!(failure.entry_id, expected_id);
    assert_eq!(failure.organisation_id, None);
}

#[test]
fn integrity_bands_keep_verdicts_separate() {
    let key = b"key";
    let tenant_a = tenant("01920000-0000-7000-8000-00000000a001");
    let tenant_b = tenant("01920000-0000-7000-8000-00000000b002");
    let mut band_a = band_chain(Some(tenant_a), key, 2);
    let band_b = band_chain(Some(tenant_b), key, 1);
    band_a[1].lines[0].balance_after = money("99.00");
    band_a[1].hash = Some(compute_entry_hash_v3(&band_a[1], key));

    let report = verify_integrity_bands(
        &[
            AuditBand {
                organisation_id: Some(tenant_a),
                entries: band_a,
            },
            AuditBand {
                organisation_id: Some(tenant_b),
                entries: band_b,
            },
        ],
        |_| Ok(key.to_vec()),
    );

    assert!(!report.bands[0].valid, "tenant A has balance drift");
    assert!(report.bands[1].valid, "tenant B is unaffected");
    assert!(report
        .failures
        .iter()
        .any(|failure| failure.kind == AuditFailureKind::BalanceDrift
            && failure.organisation_id == Some(tenant_a)));
}

#[test]
fn empty_ledger_has_no_bands_and_is_ok() {
    let report = verify_chain_bands(&[]);
    assert!(report.ok());
    assert_eq!(report.entries_checked, 0);
    assert!(report.bands.is_empty());
}

#[test]
fn existing_single_band_report_is_unchanged() {
    let key = b"key";
    let entries = correct_chain(key);
    let report = verify_chain(&entries);
    assert!(report.ok());
    assert_eq!(report.entries_checked, 2);
    assert_eq!(report.lines_checked, 0);
    assert!(
        report.bands.is_empty(),
        "a pure single-band verification keeps the legacy shape"
    );

    let default = serde_json::to_value(AuditReport::default()).expect("report json");
    assert_eq!(
        default,
        serde_json::json!({
            "entries_checked": 0,
            "lines_checked": 0,
            "failures": []
        })
    );
}
