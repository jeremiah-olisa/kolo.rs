use super::*;

#[test]
fn redact_replaces_identifier_text_and_keeps_the_kind() {
    let cases = [
        KoloError::NotFound("Account 3f2a not found.".to_owned()),
        KoloError::Validation("Account '1010' has postings".to_owned()),
        KoloError::Conflict("duplicate".to_owned()),
        KoloError::PeriodLocked("period 2026-03".to_owned()),
    ];
    for error in cases {
        let code = error.code();
        let redacted = error.redact("Account not found.");
        assert_eq!(redacted.code(), code, "redaction must not change the code");
        assert!(redacted.to_string().contains("Account not found."));
    }
}

#[test]
fn redact_leaves_transport_safe_variants_untouched() {
    let original = KoloError::Store("connection refused".to_owned()).to_string();
    let redacted = KoloError::Store("connection refused".to_owned()).redact("Account not found.");
    assert_eq!(redacted.to_string(), original);

    let timeout = KoloError::Timeout("statement timeout".to_owned());
    assert_eq!(timeout.code(), "timeout");
    assert_eq!(
        timeout.redact("ignored").to_string(),
        "timeout: statement timeout"
    );
}
