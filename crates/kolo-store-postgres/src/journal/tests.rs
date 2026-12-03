use super::*;

#[test]
fn microsecond_truncation_is_stable() {
    let ts = Timestamp::from_unix_nanos(1_704_067_200_123_456_789);
    assert_eq!(
        truncate_microseconds(ts).format_dotnet_o(),
        "2024-01-01T00:00:00.1234560Z"
    );
}

#[test]
fn sequence_conflicts_are_retryable() {
    let conflict = map_write_error(sqlx::Error::Protocol("x".into()));
    assert!(!is_retryable(&conflict));
    assert!(is_retryable(&KoloError::Conflict("x".into())));
}

#[test]
fn generated_ids_are_valid_ledger_ids() {
    let id = new_ledger_id();
    assert!(!id.is_zero());
    assert_eq!(id.to_string().len(), 36);
}
