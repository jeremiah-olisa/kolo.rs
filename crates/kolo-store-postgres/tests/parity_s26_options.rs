//! S26-B04/B05: retry and lock options are validated, and every problem is
//! reported by one configuration error.

use kolo_core::KoloError;
use kolo_store_postgres::{PostgresConfig, PostgresStore};

#[test]
fn t_s26_b04_retry_and_lock_options_validated() {
    PostgresConfig::default()
        .validate()
        .expect("the defaults are valid");

    let zero_attempts = PostgresConfig {
        max_sequence_attempts: 0,
        ..PostgresConfig::default()
    };
    let message = config_message(
        zero_attempts
            .validate()
            .expect_err("zero attempts are invalid"),
    );
    assert!(message.contains("max_sequence_attempts"), "{message}");

    let inverted = PostgresConfig {
        retry_base_ms: 500,
        retry_cap_ms: 100,
        ..PostgresConfig::default()
    };
    let message = config_message(inverted.validate().expect_err("cap below base is invalid"));
    assert!(message.contains("retry_cap_ms"), "{message}");
    assert!(message.contains("retry_base_ms"), "{message}");

    let zero_lock = PostgresConfig {
        lock_timeout_ms: 0,
        ..PostgresConfig::default()
    };
    let message = config_message(zero_lock.validate().expect_err("zero lock timeout"));
    assert!(message.contains("lock_timeout_ms"), "{message}");
}

/// The store refuses the same configuration before it opens a pool, so a bad
/// option can never reach a live connection.
#[tokio::test]
async fn t_s26_b04_connect_refuses_invalid_config() {
    let config = PostgresConfig {
        max_sequence_attempts: 0,
        ..PostgresConfig::default()
    };

    let error = PostgresStore::connect_with_config(
        "postgres://postgres:postgres@127.0.0.1:1/kolo_test",
        "finance",
        config,
    )
    .await
    .expect_err("an invalid retry configuration is refused before connecting");
    assert!(matches!(error, KoloError::Config(_)), "{error:?}");
    assert!(
        error.to_string().contains("max_sequence_attempts"),
        "{error}"
    );
}

#[test]
fn t_s26_b05_all_option_problems_in_one_error() {
    // Rust splits the C# `LedgerOptions` surface between `LedgerConfig`, the
    // HMAC key loader and this connection/retry configuration. Every option
    // owned here is still reported by one error.
    let config = PostgresConfig {
        max_sequence_attempts: 0,
        retry_base_ms: 500,
        retry_cap_ms: 100,
        retry_deadline_ms: 0,
        lock_timeout_ms: 0,
        statement_timeout_ms: 0,
        ..PostgresConfig::default()
    };

    let message = config_message(config.validate().expect_err("every option is invalid"));
    for field in [
        "max_sequence_attempts",
        "retry_base_ms",
        "retry_cap_ms",
        "retry_deadline_ms",
        "lock_timeout_ms",
        "statement_timeout_ms",
    ] {
        assert!(message.contains(field), "missing {field}: {message}");
    }
    assert_eq!(
        message.split("; ").count(),
        5,
        "each problem is reported once: {message}"
    );
}

fn config_message(error: KoloError) -> String {
    match error {
        KoloError::Config(message) => message,
        other => panic!("expected a configuration error, got {other:?}"),
    }
}
