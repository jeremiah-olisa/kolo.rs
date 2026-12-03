//! Unit tests for the composition root's pure environment parsing.

use crate::env::{parse_bool, parse_ledger_id, parse_permissions};

#[test]
fn parses_canonical_guid_into_ledger_id() {
    let id =
        parse_ledger_id("00112233-4455-6677-8899-aabbccddeeff").expect("canonical GUID must parse");

    assert_eq!(id.to_string(), "00112233-4455-6677-8899-aabbccddeeff");
}

#[test]
fn rejects_non_guid_organisation_id() {
    assert!(parse_ledger_id("not-a-guid").is_err());
}

#[test]
fn parses_known_boolean_spellings() {
    assert_eq!(parse_bool("true"), Some(true));
    assert_eq!(parse_bool("YES"), Some(true));
    assert_eq!(parse_bool("0"), Some(false));
    assert_eq!(parse_bool("off"), Some(false));
    assert_eq!(parse_bool("maybe"), None);
}

#[test]
fn parses_comma_separated_permissions() {
    let permissions = parse_permissions(Some(
        " finance.account.manage, finance.journal.post ,, ".to_owned(),
    ));

    assert_eq!(
        permissions,
        vec![
            "finance.account.manage".to_owned(),
            "finance.journal.post".to_owned(),
        ]
    );
}
