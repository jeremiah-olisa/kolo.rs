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

#[test]
fn every_redactable_variant_hides_its_internal_text() {
    // These five variants can carry identifiers from a store/domain lookup and
    // are replaced when `include_error_details` is false.
    let cases = [
        (
            KoloError::Validation("account 3f2a".to_owned()),
            "validation_failed",
        ),
        (
            KoloError::PermissionDenied("realm 3f2a".to_owned()),
            "permission_denied",
        ),
        (KoloError::NotFound("account 3f2a".to_owned()), "not_found"),
        (KoloError::Conflict("entry 3f2a".to_owned()), "conflict"),
        (
            KoloError::PeriodLocked("period 3f2a".to_owned()),
            "period_locked",
        ),
    ];

    for (error, expected_code) in cases {
        let redacted = error.redact("caller-safe message");
        assert_eq!(
            redacted.code(),
            expected_code,
            "code must survive redaction"
        );
        assert!(
            !redacted.to_string().contains("3f2a"),
            "redaction must drop the internal identifier"
        );
        assert!(redacted.to_string().contains("caller-safe message"));
    }
}

#[test]
fn every_variant_keeps_its_code_under_redaction() {
    let serialization = serde_json::from_str::<i32>("not-json").expect_err("must fail");
    let cases = [
        (KoloError::Validation(String::new()), "validation_failed"),
        (
            KoloError::PermissionDenied(String::new()),
            "permission_denied",
        ),
        (KoloError::Config(String::new()), "configuration_invalid"),
        (KoloError::NotFound(String::new()), "not_found"),
        (KoloError::Conflict(String::new()), "conflict"),
        (KoloError::PeriodLocked(String::new()), "period_locked"),
        (KoloError::Integrity(String::new()), "integrity_violation"),
        (KoloError::Store(String::new()), "store_error"),
        (KoloError::Timeout(String::new()), "timeout"),
        (
            KoloError::Serialization(serialization),
            "serialization_error",
        ),
    ];

    for (error, expected_code) in cases {
        assert_eq!(error.code(), expected_code);
        assert_eq!(
            error.redact("caller-safe message").code(),
            expected_code,
            "redaction must never change a variant"
        );
    }
}

#[test]
fn internal_variants_are_generic_at_the_transport_boundary() {
    // Config, Integrity, Store, Timeout and Serialization are rendered by the
    // transport as fixed strings; `redact` leaves them alone because there is
    // nothing caller-safe to keep.
    let serialization = serde_json::from_str::<i32>("not-json").expect_err("must fail");
    let cases = [
        KoloError::Config("key 3f2a".to_owned()),
        KoloError::Integrity("hash 3f2a".to_owned()),
        KoloError::Store("select * from ledger".to_owned()),
        KoloError::Timeout("statement_timeout".to_owned()),
        KoloError::Serialization(serialization),
    ];

    for error in cases {
        let code = error.code();
        let redacted = error.redact("ignored");
        assert_eq!(redacted.code(), code);
    }
}

#[test]
fn public_message_matches_the_transport_contract_for_every_variant() {
    let serialization = serde_json::from_str::<serde_json::Value>("{").expect_err("invalid JSON");
    let cases = [
        (
            KoloError::Validation("detail".to_owned()),
            "validation_failed",
            "detail",
        ),
        (
            KoloError::PermissionDenied("finance.journal.post".to_owned()),
            "permission_denied",
            "finance.journal.post",
        ),
        (
            KoloError::Config("secret config".to_owned()),
            "configuration_invalid",
            "configuration invalid",
        ),
        (
            KoloError::NotFound("missing".to_owned()),
            "not_found",
            "missing",
        ),
        (
            KoloError::Conflict("duplicate".to_owned()),
            "conflict",
            "duplicate",
        ),
        (
            KoloError::PeriodLocked("2026-01".to_owned()),
            "period_locked",
            "2026-01",
        ),
        (
            KoloError::Integrity("hash secret".to_owned()),
            "integrity_violation",
            "ledger integrity check failed",
        ),
        (
            KoloError::Store("select * from secrets".to_owned()),
            "store_error",
            "storage operation failed",
        ),
        (
            KoloError::Timeout("statement_timeout secret".to_owned()),
            "timeout",
            "storage operation timed out",
        ),
        (
            KoloError::Serialization(serialization),
            "serialization_error",
            "request or response serialization failed",
        ),
    ];

    for (error, code, message) in cases {
        assert_eq!(error.code(), code);
        assert_eq!(error.public_message(), message);
    }
}
