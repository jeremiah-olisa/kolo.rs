use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};

use super::*;

fn id(text: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(text).expect("canonical GUID")
}

fn money(text: &str) -> Money {
    text.parse().expect("decimal money")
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
        id: id("00000000-0000-0000-0000-00000000000a"),
        account_id: id(account),
        amount: money(amount),
        is_debit: debit,
        currency: "USD".into(),
        balance_before: money(before),
        balance_after: money(after),
        description: None,
        created_by_user_id: None,
        metadata_json: None,
        account_type: Some(account_type),
    }
}

fn entry(sequence: i64, lines: Vec<JournalLineV3>) -> JournalEntryV3 {
    JournalEntryV3 {
        id: None,
        hash: None,
        sequence_number: sequence,
        reference: format!("REF-{sequence}"),
        description: "d".into(),
        previous_hash: "GENESIS".into(),
        source: "API".into(),
        is_reversal: false,
        signature_version: "HMAC-SHA256-v3".into(),
        organisation_id: Some(id("00112233-4455-6677-8899-aabbccddeeff")),
        book_id: id("ffffffff-ffff-ffff-ffff-ffffffffffff"),
        key_id: None,
        created_by_user_id: "u".into(),
        created_by_user_name: None,
        approved_by_user_id: None,
        approved_at: Some(Timestamp::UNIX_EPOCH),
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

#[test]
fn journal_records_serialize_wire_conventions() {
    let mut entry = entry(
        7,
        vec![line(
            "00112233-4455-6677-8899-aabbccddeeff",
            AccountType::Asset,
            "1.00",
            true,
            "0",
            "1.00",
        )],
    );

    let json = serde_json::to_string(&entry).expect("serialise entry");
    assert!(json.contains("\"organisation_id\":\"00112233-4455-6677-8899-aabbccddeeff\""));
    assert!(json.contains("\"book_id\":\"ffffffff-ffff-ffff-ffff-ffffffffffff\""));
    assert!(json.contains("\"entry_date\":\"1970-01-01T00:00:00.0000000Z\""));
    assert!(json.contains("\"approved_at\":\"1970-01-01T00:00:00.0000000Z\""));
    assert!(json.contains("\"amount\":\"1.00\""));

    let decoded: JournalEntryV3 = serde_json::from_str(&json).expect("deserialise entry");
    entry.lines[0].amount = money("1.0");
    assert_eq!(decoded.organisation_id, entry.organisation_id);
    assert_eq!(decoded.book_id, entry.book_id);
    assert_eq!(decoded.approved_at, entry.approved_at);
    assert_eq!(decoded.lines[0].balance_after.to_plain_string(), "1.00");

    let broken = json.replace("00112233-4455-6677-8899-aabbccddeeff", "not-a-guid");
    assert!(serde_json::from_str::<JournalEntryV3>(&broken).is_err());
}

#[test]
fn recompute_agrees_with_the_csharp_per_entry_balance_rule() {
    let cash = "00112233-4455-6677-8899-aabbccddeeff";
    let payable = "10000000-0000-0000-0000-000000000000";
    let entries = vec![entry(
        1,
        vec![
            line(cash, AccountType::Asset, "10.00", true, "0", "10.00"),
            // Credit-normal account: a 10 credit increases the natural balance.
            line(
                payable,
                AccountType::Liability,
                "10.00",
                false,
                "0",
                "10.00",
            ),
        ],
    )];
    let report = recompute_entry_balances(&entries).expect("recompute");
    assert_eq!(report.lines_checked, 2);
    assert!(report.drift.is_empty());
}

#[test]
fn recompute_reports_a_mutated_balance_without_repair() {
    let cash = "00112233-4455-6677-8899-aabbccddeeff";
    let entries = vec![entry(
        1,
        vec![line(cash, AccountType::Asset, "10.00", true, "0", "11.00")],
    )];
    let report = recompute_entry_balances(&entries).expect("recompute");
    assert_eq!(report.lines_checked, 1);
    assert_eq!(report.drift.len(), 1);
    assert_eq!(report.drift[0].sequence_number, 1);
    assert_eq!(report.drift[0].stored_after.format_f8(), "11.00000000");
    assert_eq!(report.drift[0].computed_after.format_f8(), "10.00000000");
    // Reporting must not mutate the stored line.
    assert_eq!(entries[0].lines[0].balance_after.to_plain_string(), "11.00");
}

#[test]
fn recompute_reports_a_broken_running_chain_across_entries() {
    let cash = "00112233-4455-6677-8899-aabbccddeeff";
    let entries = vec![
        entry(
            1,
            vec![line(cash, AccountType::Asset, "10.00", true, "0", "10.00")],
        ),
        entry(
            2,
            vec![line(
                cash,
                AccountType::Asset,
                "5.00",
                true,
                "10.00",
                "15.00",
            )],
        ),
        entry(
            3,
            vec![line(
                cash,
                AccountType::Asset,
                "1.00",
                true,
                "99.00",
                "100.00",
            )],
        ),
    ];
    let report = recompute_entry_balances(&entries).expect("recompute");
    assert_eq!(report.drift.len(), 1);
    assert_eq!(report.drift[0].sequence_number, 3);
    assert_eq!(report.drift[0].computed_before.format_f8(), "15.00000000");
    assert_eq!(report.drift[0].stored_before.format_f8(), "99.00000000");
}
