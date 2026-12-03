use kolo_core::records::AccountType;
use kolo_core::LedgerId;

use crate::constants::MAX_IDENTIFIER_LEN;
use crate::store::{
    account_type_from_text, account_type_to_text, parse_ledger_id, validate_schema,
};

#[test]
fn schema_validation_rejects_injection_and_bad_identifiers() {
    assert!(validate_schema("public; drop").is_err());
    assert!(validate_schema("public drop").is_err());
    assert!(validate_schema("finance;").is_err());
    assert!(validate_schema("Finance").is_err());
    assert!(validate_schema("1finance").is_err());
    assert!(validate_schema("finance-2").is_err());
    assert!(validate_schema("").is_err());
}

#[test]
fn schema_validation_accepts_plain_postgres_identifiers() {
    assert!(validate_schema("finance").is_ok());
    assert!(validate_schema("_internal").is_ok());
    assert!(validate_schema("finance_2").is_ok());
}

#[test]
fn schema_validation_enforces_postgres_identifier_length() {
    let maximum = "a".repeat(MAX_IDENTIFIER_LEN);
    assert!(validate_schema(&maximum).is_ok());

    let too_long = "a".repeat(MAX_IDENTIFIER_LEN + 1);
    assert!(validate_schema(&too_long).is_err());
}

#[test]
fn account_type_text_codec_round_trips() {
    let cases = [
        ("Asset", AccountType::Asset),
        ("Liability", AccountType::Liability),
        ("Equity", AccountType::Equity),
        ("Revenue", AccountType::Revenue),
        ("Expense", AccountType::Expense),
    ];

    for (text, account_type) in cases {
        assert_eq!(account_type_to_text(account_type), text);
        assert_eq!(account_type_from_text(text), Some(account_type));
    }

    assert_eq!(account_type_from_text("asset"), None);
    assert_eq!(account_type_from_text(""), None);
    assert_eq!(account_type_from_text("other"), None);
}

#[test]
fn ledger_ids_parse_from_canonical_dotnet_strings() {
    let id = LedgerId::from_bytes([
        0x33, 0x22, 0x11, 0x00, 0x55, 0x44, 0x77, 0x66, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ]);
    let text = id.to_string();

    assert_eq!(text, "00112233-4455-6677-8899-aabbccddeeff");
    assert_eq!(parse_ledger_id(&text).expect("canonical GUID"), id);
    assert!(parse_ledger_id("not-a-guid").is_err());
}
