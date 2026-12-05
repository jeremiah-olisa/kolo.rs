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

fn test_env(hmac_key: Option<String>, hmac_key_ring: Option<String>) -> crate::env::Env {
    crate::env::Env {
        database_url: "postgres://localhost/kolo".to_owned(),
        schema: "finance".to_owned(),
        bind: "127.0.0.1:0".to_owned(),
        multi_tenant: false,
        organisation_id: None,
        permissions: Vec::new(),
        auth_jwt_secret: None,
        allow_system_account_posting: false,
        include_error_details: true,
        require_distinct_approver: false,
        approver_permission: "finance.journal.post".to_owned(),
        hmac_key,
        hmac_key_ring,
        hmac_key_id: Some("k1".to_owned()),
        jobs_enabled: true,
        access_log: true,
    }
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[test]
fn t_s07a_b07_hmac_key_fails_closed() {
    use crate::keys::load_hash_key;

    let too_short = test_env(Some(b64(&[7u8; 20])), None);
    let error = load_hash_key(&too_short).err().expect("20 bytes must fail");
    assert!(error.to_string().contains("at least 32 bytes"), "{error}");

    let accepted = test_env(Some(b64(&[7u8; 32])), None);
    load_hash_key(&accepted).expect("32 bytes must load");

    let missing = test_env(None, None);
    let error = load_hash_key(&missing)
        .err()
        .expect("missing key must fail");
    assert!(error.to_string().contains("KOLO_HMAC_KEY"), "{error}");

    let ring = test_env(None, Some(format!("{{\"k1\":\"{}\"}}", b64(&[9u8; 32]))));
    load_hash_key(&ring).expect("ring key of 32 bytes must load");

    let short_ring = test_env(None, Some(format!("{{\"k1\":\"{}\"}}", b64(&[9u8; 16]))));
    assert!(
        load_hash_key(&short_ring).is_err(),
        "16-byte ring key must fail"
    );
}

#[test]
fn t_s26_b03_hmac_key_length_and_base64_validated() {
    use crate::keys::load_hash_key;

    // Three decoded bytes are far below the 32-byte minimum.
    let three_bytes = test_env(Some(b64(&[1u8, 2, 3])), None);
    let error = load_hash_key(&three_bytes)
        .err()
        .expect("three bytes must be rejected by name");
    assert!(error.to_string().contains("KOLO_HMAC_KEY"), "{error}");
    assert!(error.to_string().contains("32 bytes"), "{error}");

    // A 32-byte value that is not Base64 is rejected by the decoder, still
    // naming the same key.
    let not_base64 = test_env(Some("not-base64-@@@".to_owned()), None);
    let error = load_hash_key(&not_base64)
        .err()
        .expect("non-Base64 must be rejected");
    assert!(error.to_string().contains("KOLO_HMAC_KEY"), "{error}");
    assert!(error.to_string().contains("Base64"), "{error}");

    // Ring keys go through the same length and encoding checks.
    let short_ring = test_env(None, Some(format!("{{\"k1\":\"{}\"}}", b64(&[1u8, 2, 3]))));
    let error = load_hash_key(&short_ring)
        .err()
        .expect("a short ring key must be rejected");
    assert!(error.to_string().contains("KOLO_HMAC_KEY_RING"), "{error}");
}
