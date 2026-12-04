use axum::http::StatusCode;
use kolo_core::{KoloError, LedgerConfig, LedgerFeatures};
use serde_json::{json, Value};

use crate::api_error::{error_body, error_status};
use crate::health::health_body;

#[test]
fn error_status_maps_every_variant_to_a_stable_status() {
    let serialization = serde_json::from_str::<Value>("{").expect_err("invalid JSON");
    let cases = [
        (
            KoloError::Validation("bad request".into()),
            StatusCode::BAD_REQUEST,
        ),
        (
            KoloError::PermissionDenied("finance.account.manage".into()),
            StatusCode::FORBIDDEN,
        ),
        (
            KoloError::Config("bad config".into()),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
        (
            KoloError::NotFound("no.such.operation".into()),
            StatusCode::NOT_FOUND,
        ),
        (
            KoloError::Conflict("already exists".into()),
            StatusCode::CONFLICT,
        ),
        (
            KoloError::PeriodLocked("2026-01".into()),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            KoloError::Integrity("chain mismatch".into()),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
        (
            KoloError::Store("connection refused".into()),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
        (
            KoloError::Timeout("statement timeout".into()),
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (
            KoloError::Serialization(serialization),
            StatusCode::BAD_REQUEST,
        ),
    ];

    for (error, expected) in cases {
        assert_eq!(
            error_status(&error),
            expected,
            "unexpected status for {error}"
        );
    }
}

#[test]
fn error_body_has_code_and_message_without_internal_text() {
    let error = KoloError::Store("connection refused: password=secret".into());
    let body = error_body(&error);

    assert_eq!(body["code"].as_str(), Some("store_error"));
    assert_eq!(body["message"].as_str(), Some("storage operation failed"));
    assert!(!body.to_string().contains("password=secret"));
}

#[test]
fn error_body_hides_internal_text_for_every_internal_variant() {
    let serialization = serde_json::from_str::<Value>("{").expect_err("invalid JSON");
    let cases = [
        (
            KoloError::Config("key 3f2a".into()),
            "configuration_invalid",
        ),
        (
            KoloError::Integrity("hash 3f2a".into()),
            "integrity_violation",
        ),
        (KoloError::Store("select * from t".into()), "store_error"),
        (
            KoloError::Timeout("statement_timeout 3f2a".into()),
            "timeout",
        ),
        (
            KoloError::Serialization(serialization),
            "serialization_error",
        ),
    ];

    for (error, expected_code) in cases {
        let body = error_body(&error);
        assert_eq!(body["code"].as_str(), Some(expected_code));
        let message = body["message"].as_str().expect("message");
        assert!(
            !message.contains("3f2a") && !message.contains("select *"),
            "{expected_code} leaked internal text: {message}"
        );
        assert!(
            !message.is_empty(),
            "{expected_code} must still explain the class of failure"
        );
    }
}

#[test]
fn health_is_ok_and_lists_operations() {
    let operations = vec!["accounts.create_account", "journal.record_entry"];
    let body = health_body(&LedgerConfig::default(), operations);

    assert_eq!(body["status"].as_str(), Some("ok"));
    assert_eq!(body["features"]["degraded"].as_bool(), Some(false));
    assert_eq!(body["features"]["multi_tenant"].as_bool(), Some(false));
    assert_eq!(
        body["operations"],
        json!(["accounts.create_account", "journal.record_entry"])
    );
}

#[test]
fn health_reports_degraded_when_a_feature_is_disabled() {
    let config = LedgerConfig {
        features: LedgerFeatures {
            access_log: false,
            ..LedgerFeatures::default()
        },
        ..LedgerConfig::default()
    };
    let body = health_body(&config, Vec::new());

    assert_eq!(body["status"].as_str(), Some("degraded"));
    assert_eq!(body["features"]["degraded"].as_bool(), Some(true));
    let disabled = body["features"]["disabled"]
        .as_array()
        .expect("disabled flags must be an array");
    assert!(disabled
        .iter()
        .any(|flag| flag.as_str() == Some("access_log")));
    assert_eq!(body["operations"], json!([]));
}
